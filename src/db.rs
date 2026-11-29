use matrix_sdk::{
    ruma::{
        RoomId, UserId, EventId, OwnedEventId,
    }
};
use std::{
    path::PathBuf,
    sync::Arc, 
};
use tokio_rusqlite::{params, Connection, OptionalExtension};
use anyhow::{Result, Context};

use crate::reminder::{
    RawReminder, Reminder, ReminderData, ReminderStatus, 
    ReminderError,
    RawReminderButtons, ReminderButtons
};
use crate::list::{
    ListScopes, StateKey, PageState, 
    ListButtons, RawListButtons, 
    RawStatRow, ReminderStats, StatusCount
};
use crate::settings::{SettingError, RawSetting};
use jiff::{Timestamp, Unit, civil::{DateTime as CivilDateTime}};

struct Migration {
    version: i32,
    sql: &'static str,
}

const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        sql: include_str!("../migrations/000_init.sql"),
    },
    Migration {
        version: 2,
        sql: include_str!("../migrations/001_settings.sql"),
    },
    Migration {
        version: 3,
        sql: include_str!("../migrations/002_states.sql"),
    },
    Migration {
        version: 4,
        sql: include_str!("../migrations/003_schedule.sql"),
    },
];

/// Database initialization.
pub async fn init_db(data_dir: &PathBuf) -> Result<Connection> {
    let path = data_dir.join("remindrix.db");
    let conn = Connection::open(&path).await
        .with_context(|| format!("Failed to open database at {:?}", path))?;

    run_migrations(&conn).await?;

    Ok(conn)
}

/// DB Migration.
async fn run_migrations(conn: &Connection) -> Result<()> {
    // Get current version.
    let current_version: i32 = conn.call(|c| {
        c.query_row("PRAGMA user_version", [], |row| row.get(0))
    }).await.unwrap_or(0);

    if current_version as usize >= MIGRATIONS.len() {
        tracing::info!("Database is up to date (version {})", current_version);
        return Ok(());
    }

    tracing::info!("Starting migrations: current version {}, target version {}", 
        current_version, MIGRATIONS.len());

    // Queries.
    conn.call(move |c| -> Result<(), tokio_rusqlite::Error> {
        let tx = c.transaction()?;
        
        for migration in MIGRATIONS.iter().filter(|m| m.version > current_version) {
            tracing::info!("Applying migration version {}", migration.version);
            
            tx.execute_batch(migration.sql)?;

            // Update PRAGMA user_version.
            let pragma_query = format!("PRAGMA user_version = {}", migration.version);
            tx.execute(&pragma_query, [])?;
        }

        tx.commit()?;
        Ok(())

        // Ok::<_, tokio_rusqlite::Error>(())
        // We can use OK(()) without turbo-fish if we specify
        // -> Result<(), tokio_rusqlite::Error> in function result.
    }).await.map_err(|e| anyhow::anyhow!("Migration failed: {}", e))?;

    tracing::info!("Database migration completed successfully");
    Ok(())
}

// ===== Repositories ======
#[derive(Clone, Debug)]
pub struct DbContext {
    pub reminders: ReminderRepository,
    pub settings: SettingRepository,
    pub list: ListRepository,
}

/// Reminder Repository.
#[derive(Clone, Debug)]
pub struct ReminderRepository {
    conn: Arc<Connection>,
}

impl ReminderRepository {
    pub fn new(conn: Arc<Connection>) -> Self {
        Self { conn }
    }
    /// Save ReminderData to DB and return Reminder.
    pub async fn save_reminder(&self, data: ReminderData) -> Result<Reminder, ReminderError> {
        let conn = self.conn.clone();
        
        let room_id = data.room_id.to_string();
        let text = data.text.clone();
        let target_time = data.civil_dt.to_string();
        let utc_time = data.utc_dt.to_string();
        let tz = data.tz.iana_name().unwrap_or("UTC").to_string();
        let created_by = data.created_by.to_string();
        let created_at = Timestamp::now().round(Unit::Second)?.to_string();
        let (delegation_kind, target_user_id) = data.delegation.to_raw();
        let (schedule_type, schedule) = data.schedule.to_raw();

        let result = conn.call(move |c| {
            c.execute(
                "INSERT INTO reminders
                 (room_id, text, target_time, utc_time, tz, created_at, created_by, target_user_id, delegation_kind, schedule_type, schedule) 
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    &room_id, 
                    &text, 
                    &target_time, 
                    &utc_time, 
                    &tz, 
                    &created_at, 
                    &created_by,
                    &target_user_id,
                    &delegation_kind,
                    &schedule_type,
                    &schedule
                ],
            )?;
            
            let id = c.last_insert_rowid();

            Ok(Reminder {
                id,
                data,
                status: ReminderStatus::Pending,
            })
        }).await?;

        Ok(result)
    }

    /// Get all reminders filtered by status, typically for restoring.
    pub async fn get_by_status(&self, status: ReminderStatus) -> Result<Vec<RawReminder>, ReminderError> {
        let conn = self.conn.clone();
        // let status = status as i64;
        
        let reminders = conn.call(move |conn| {
            let query = "
                SELECT id, 
                room_id, 
                text, 
                target_time, 
                utc_time, 
                tz, 
                created_by, 
                status, 
                target_user_id, 
                delegation_kind,
                schedule_type,
                schedule 
                FROM reminders WHERE status = ?1
                ORDER BY utc_time";
            let mut stmt = conn.prepare(&query)?;
            let mut rows = stmt.query(params![status as i64])?;

            let mut result: Vec<RawReminder> = Vec::new();
            
            while let Some(row) = rows.next()? {
                result.push(RawReminder {
                    id: row.get(0)?,
                    room_id: row.get(1)?,
                    text: row.get(2)?,
                    target_time: row.get(3)?,
                    utc_time: row.get(4)?,
                    tz: row.get(5)?,
                    created_by: row.get(6)?,
                    status: row.get(7)?,
                    target_user_id: row.get(8)?,
                    delegation_kind: row.get(9)?,
                    schedule_type: row.get(10)?,
                    schedule: row.get(11)?,
                });
            }
            
            Ok(result)
        }).await?;

        Ok(reminders)
    }

    /// Get one RawReminder by id.
    pub async fn get_by_id(&self, id: i64) -> Result<RawReminder, ReminderError> {
        let conn = self.conn.clone();

        let reminder = conn.call(move |conn| {
            let result: RawReminder = conn.query_row(
                "SELECT
                 id, 
                 room_id, 
                 text, 
                 target_time, 
                 utc_time, 
                 tz, 
                 created_by, 
                 status, 
                 target_user_id, 
                 delegation_kind,
                 schedule_type,
                 schedule 
                 FROM reminders WHERE id = ?1 LIMIT 1;",
                params![id],

                |row| {
                    Ok(RawReminder {
                        id: row.get(0)?,
                        room_id: row.get(1)?,
                        text: row.get(2)?,
                        target_time: row.get(3)?,
                        utc_time: row.get(4)?,
                        tz: row.get(5)?,
                        created_by: row.get(6)?,
                        status: row.get(7)?,
                        target_user_id: row.get(8)?,
                        delegation_kind: row.get(9)?,
                        schedule_type: row.get(10)?,
                        schedule: row.get(11)?,
                    })
                },
            )?;

            Ok(result)
        }).await?;

        Ok(reminder)
    }

    /// Get reminder status.
    pub async fn get_reminder_status(&self, id: i64) -> Result<ReminderStatus, ReminderError> {
        let conn = self.conn.clone();

        let status = conn.call(move |conn| {
            let value: i64 = conn.query_row(
                "SELECT status FROM reminders WHERE id = ?1 LIMIT 1;",
                params![id],

                |r| {
                    r.get(0)
                },
            )?;

            Ok(value)
        }).await?;

        let reminder_status: ReminderStatus = status.into();

        Ok(reminder_status)
    }

    /// Update the status of a single reminder by its ID.
    pub async fn update_reminder_status(&self, id: i64, status: ReminderStatus) -> Result<(), ReminderError> {
        let conn = self.conn.clone();

        let _ = conn.call(move |c| {
            c.execute("UPDATE reminders SET status = ?1 WHERE id = ?2", params![status as i64, id])?;
            
            Ok(())
        }).await.inspect_err(|e| {
            tracing::error!(error = %e, "Failed to update reminder #{} status to {:?}", id, status);
        })?;
        
        Ok(())
    }

    /// Update all reminder statuses in the Room.
    pub async fn update_reminder_status_by_room(&self, room_id: &RoomId, status: ReminderStatus) -> Result<(), ReminderError> {
        let conn = self.conn.clone();
        let s_room_id = room_id.to_string();

        let _ = conn.call(move |c| {
            c.execute("UPDATE reminders SET status = ?1 WHERE room_id = ?2", params![status as i64, s_room_id])?;
            
            Ok(())
        }).await.inspect_err(|e| {
            tracing::error!(error = %e, "Failed to update reminders status in room {:?} to {:?}", room_id, status);
        })?;
        
        Ok(())
    }

    /// Update reminder statuses based on a Vec of IDs.
    pub async fn update_reminders_status(&self, ids: Vec<i64>, status: ReminderStatus) -> Result<(), ReminderError> {
        let conn = self.conn.clone();

        // let placeholders = vec!["?"; ids.len()].join(", ");
        let placeholders: String = std::iter::repeat("?")
            .take(ids.len())
            .collect::<Vec<_>>()
            .join(", ");
        let query = format!("UPDATE reminders SET status = ?1 WHERE id IN ({})", placeholders);

        let _ = conn.call(move |c| {
            let mut all_params: Vec<_> = vec![status as i64];
            all_params.extend(ids.iter());
            let params = tokio_rusqlite::params_from_iter(all_params);
            
            c.execute(&query, params)?;
            
            Ok(())
        }).await.inspect_err(|e| {
            tracing::error!(error = %e, "Failed to update reminders #{:?} status to {:?}", placeholders, status);
        })?;
        
        Ok(())
    }

    /// Update time of the reminder, used for recurring reminders.
    pub async fn update_reminder_time(&self, id: i64, utc_time: Timestamp, civil_dt: CivilDateTime) -> Result<(), tokio_rusqlite::Error> {
        let conn = self.conn.clone();
        // let utc_dt = utc_time.to_string();
        // let target_time = civil_dt.to_string();

        let _ = conn.call(move |c| {
            c.execute(
                "UPDATE reminders SET utc_time = ?1, target_time = ?2 WHERE id = ?3",
                params![&utc_time.to_string(), &civil_dt.to_string(), &id]
            )?;
            
            Ok(())
        }).await?;
        
        Ok(())
    }

    // === Relations ===
    pub async fn set_reminder_message(&self, message_id: &EventId, room_id: &RoomId, reminder_id: i64) -> Result<(), ReminderError> {
        let conn = self.conn.clone();
        let message_id = message_id.to_string();
        let room_id = room_id.to_string();
        // let value = serde_json::to_string(&relation).unwrap_or(String::from(""));

        let _ = conn.call(move |conn| {
            conn.execute(
                "INSERT INTO message_states (event_id, room_id, key, value, created_at) 
                VALUES (?1, ?2, ?3, ?4, ?5)
                ON CONFLICT(event_id, room_id, key) 
                DO UPDATE SET value=excluded.value, created_at=excluded.created_at;",
                params![&message_id, &room_id, &StateKey::ReminderMessage.to_string(), &reminder_id, &Timestamp::now().to_string()]
            )?;

            Ok(())
        }).await?;

        Ok(())
    }

    /// Try to get reminder id by message's EventId and update it's status.
    pub async fn update_status_by_message(&self, message_id: &EventId, status: ReminderStatus) -> Result<RawReminder, ReminderError> {
        let conn = self.conn.clone();
        let message_id = message_id.to_string();

        let reminder = conn.call(move |conn| {
            let tx = conn.transaction()?;
            let reminder_id: String = tx.query_row(
                "SELECT value FROM message_states WHERE key = ?1 AND event_id = ?2 LIMIT 1;",
                params![&StateKey::ReminderMessage.to_string(), &message_id],
                |r| r.get(0),
            ).optional()?.ok_or_else(|| ReminderError::NoMessageRelation)?;

            let reminder: RawReminder = tx.query_row(
                "SELECT
                 id, 
                 room_id, 
                 text, 
                 target_time, 
                 utc_time, 
                 tz, 
                 created_by, 
                 status, 
                 target_user_id, 
                 delegation_kind,
                 schedule_type,
                 schedule 
                 FROM reminders WHERE id = ?1 LIMIT 1;",
                params![reminder_id],

                |row| {
                    Ok(RawReminder {
                        id: row.get(0)?,
                        room_id: row.get(1)?,
                        text: row.get(2)?,
                        target_time: row.get(3)?,
                        utc_time: row.get(4)?,
                        tz: row.get(5)?,
                        created_by: row.get(6)?,
                        status: row.get(7)?,
                        target_user_id: row.get(8)?,
                        delegation_kind: row.get(9)?,
                        schedule_type: row.get(10)?,
                        schedule: row.get(11)?,
                    })
                },
            )?;

            let prev_status: ReminderStatus = reminder.status.into();

            /*
            let prev_status: ReminderStatus = tx.query_row(
                "SELECT status FROM reminders WHERE id = ?1",
                params![reminder_id],
                |r| r.get(0),
            ).optional()?.ok_or_else(|| ReminderError::NoMessageRelation)?.into();
            */

            if prev_status == status {
                tx.commit()?;
                return Err(ReminderError::SameStatusAlready(prev_status as i64));
            }

            tx.execute(
                "UPDATE reminders SET status = ?1 WHERE id = ?2",
                params![status as i64, reminder_id],
            )?;

            tx.commit()?;

            Ok(reminder)
        }).await.map_err(|e| match e {
            // The closure returns a `ReminderError` (either explicitly or via `From`
            // for `tokio_rusqlite::Error` and `tokio_rusqlite::rusqlite::Error`),
            // but the call() function wraps it in a custom Error type.
            tokio_rusqlite::Error::Error(err) => err,

            // Errors outside a closure - about connection, as I understand
            _ => ReminderError::DbCommon(e.to_string().into()),
        })?;

        // let status: ReminderStatus = status.into();
        
        Ok(reminder)
    }

    // === Reminder Buttons ===
    /// Set buttons below the reminders' messages.
    pub async fn set_reminder_buttons(&self, event_id: &EventId, room_id: &RoomId, buttons: ReminderButtons) -> Result<(), ReminderError> {
        let conn = self.conn.clone();
        let event_id = event_id.to_string();
        let room_id = room_id.to_string();
        let value = serde_json::to_string(&buttons).unwrap_or(String::from(""));

        let _ = conn.call(move |conn| {
            conn.execute(
                "INSERT INTO message_states (event_id, room_id, key, value, created_at) 
                VALUES (?1, ?2, ?3, ?4, ?5)
                ON CONFLICT(event_id, room_id, key) 
                DO UPDATE SET value=excluded.value, created_at=excluded.created_at;",
                [&event_id, &room_id, &StateKey::ReminderButtons.to_string(), &value, &Timestamp::now().to_string()]
            )?;

            Ok(())
        }).await?;

        Ok(())
    }

    /// Delete relations between reminders and messages for given reminders' ids
    /// and return deleted messages' ids. RawReminderMessage is not used (why?).
    pub async fn remove_and_get_relations_for_ids(&self, ids: Vec<i64>) -> Result<Vec<OwnedEventId>, ReminderError> {
        let conn = self.conn.clone();
        let placeholders = vec!["?"; ids.len()].join(", ");

        let messages = conn.call(move |conn| {
            let query = format!("
                DELETE FROM message_states 
                WHERE key = ?1 AND value IN ({})
                RETURNING event_id;", placeholders);

            let mut all_params: Vec<String> = vec![StateKey::ReminderMessage.to_string()];
            let ids: Vec<String> = ids.iter().map(|s| s.to_string()).collect();
            all_params.extend(ids.into_iter());
            let params = tokio_rusqlite::params_from_iter(all_params);

            let mut stmt = conn.prepare(&query)?;
            let mut rows = stmt.query(params)?;
            
            /*
            let mut result: Vec<OwnedEventId> = Vec::new();
            while let Some(row) = rows.next()? {
                result.push(RawReminderMessage {
                    message_id: row.get(0)?,
                    room_id: row.get(1)?,
                    reminder_id: row.get(2)?,
                });
            }
            */
            
            let mut result: Vec<String> = Vec::new();
            
            while let Some(row) = rows.next()? {
                result.push(row.get(0)?);
            }
            
            Ok(result)
        }).await?;

        let messages_ids: Vec<OwnedEventId> = messages
            .iter()
            .filter_map(|id| EventId::parse(id).ok())
            .collect();
            // .collect::<Result<Vec<OwnedEventId>, _>>()?;

        Ok(messages_ids)
    }

    /// Delete relations between reminders and messages based on regular cleaning parameters
    /// (lifetime in days is applied for utc_time, not created_at) and return deleted messages' ids.
    pub async fn cleanup_and_get_relations(&self, lifetime: &i32, limit: &i32) -> Result<Vec<OwnedEventId>, ReminderError> {
        let conn = self.conn.clone();
        let lifetime = lifetime.to_owned();
        let limit = limit.to_owned();

        let messages = conn.call(move |conn| {
            let query = format!("
                DELETE FROM message_states 
                WHERE key = ?1 AND value IN (
                    SELECT id FROM reminders
                    WHERE status = ?2 AND utc_time < datetime('now', '-{} days')
                    ORDER BY utc_time
                    LIMIT ?3
                )
                RETURNING event_id;", lifetime);
            let mut stmt = conn.prepare(&query)?;
            let mut rows = stmt.query(params![
                &StateKey::ReminderMessage.to_string(),
                ReminderStatus::Sent as i64,
                &limit
            ])?;

            let mut result: Vec<String> = Vec::new();
            
            while let Some(row) = rows.next()? {
                result.push(row.get(0)?);
            }

            Ok(result)
        }).await?;

        let messages_ids: Vec<OwnedEventId> = messages
            .iter()
            .filter_map(|id| EventId::parse(id).ok())
            .collect();
            // .collect::<Result<Vec<OwnedEventId>, _>>()?;

        Ok(messages_ids)
    }

    /// Delete ReminderButtons for messages' ids and return them.
    pub async fn remove_and_get_buttons(&self, messages: Vec<OwnedEventId>) -> Result<Vec<RawReminderButtons>, ReminderError> {
        let conn = self.conn.clone();
        let placeholders = vec!["?"; messages.len()].join(", ");

        let buttons = conn.call(move |conn| {
            let query = format!("
                DELETE FROM message_states 
                WHERE key = ?1 AND event_id IN ({})
                RETURNING room_id, value;", placeholders);

            let mut all_params: Vec<String> = vec![StateKey::ReminderButtons.to_string()];
            let messages: Vec<String> = messages.iter().map(|s| s.to_string()).collect();
            all_params.extend(messages.into_iter());
            let params = tokio_rusqlite::params_from_iter(all_params);

            let mut stmt = conn.prepare(&query)?;
            let mut rows = stmt.query(params)?;

            let mut result: Vec<RawReminderButtons> = Vec::new();
            
            while let Some(row) = rows.next()? {
                result.push(RawReminderButtons {
                    room_id: row.get(0)?,
                    value: row.get(1)?,
                });
            }
            
            Ok(result)
        }).await?;

        Ok(buttons)
    }
}
/// List of reminders Repository.
#[derive(Clone, Debug)]
pub struct ListRepository {
    conn: Arc<Connection>,
}

impl ListRepository {
    pub fn new(conn: Arc<Connection>) -> Self {
        Self { conn }
    }

    /// Get statistics for the help page.
    pub async fn get_list_statistics(&self, room_id: &RoomId) -> Result<ReminderStats, ReminderError> {
        let conn = self.conn.clone();
        let room_id = room_id.to_string();

        let result = conn.call(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT status, COUNT(*), SUM(COUNT(*)) OVER() 
                FROM reminders
                WHERE room_id = ?1
                GROUP BY status;"
            )?;

            let rows = stmt.query_map([&room_id], |row| {
                Ok(RawStatRow {
                    status_val: row.get(0)?,
                    count: row.get(1)?,
                    total: row.get(2)?,
                })
            })?;

            let mut total = 0;
            let mut by_status = Vec::new();

            for row_result in rows {
                let row = row_result?;
                total = row.total;
                
                by_status.push(StatusCount {
                    status: ReminderStatus::from(row.status_val),
                    count: row.count,
                });
            }

            Ok(ReminderStats { total, by_status })
        })
        .await?;

        Ok(result)
    }

    /// Get page of reminders.
    pub async fn get_by_page(&self, room_id: &RoomId, page_state: PageState) -> Result<Vec<RawReminder>, ReminderError> {
        let conn = self.conn.clone();
        let room_id_s = room_id.to_string();
        let status = page_state.scope as i64;
        let order = page_state.order.to_string();
        let page = page_state.page;
        let size = page_state.size;
        let offset = (page - 1) * size;
        
        let reminders = conn.call(move |conn| {
            let query = format!("
                SELECT id, 
                room_id, 
                text, 
                target_time, 
                utc_time, 
                tz, 
                created_by, 
                status,
                target_user_id, 
                delegation_kind,
                schedule_type,
                schedule 
                FROM reminders WHERE room_id = ?1 AND status = ?2
                ORDER BY utc_time {}
                LIMIT ?3
                OFFSET ?4", order);
            let mut stmt = conn.prepare(&query)?;
            let mut rows = stmt.query(params![room_id_s, status as i64, size, offset])?;

            let mut result: Vec<RawReminder> = Vec::new();
            
            while let Some(row) = rows.next()? {
                result.push(RawReminder {
                    id: row.get(0)?,
                    room_id: row.get(1)?,
                    text: row.get(2)?,
                    target_time: row.get(3)?,
                    utc_time: row.get(4)?,
                    tz: row.get(5)?,
                    created_by: row.get(6)?,
                    status: row.get(7)?,
                    target_user_id: row.get(8)?,
                    delegation_kind: row.get(9)?,
                    schedule_type: row.get(10)?,
                    schedule: row.get(11)?,
                });
            }
            
            Ok(result)
        }).await?;

        Ok(reminders)
    }

    /// Get current page and scope from the message event_id bound to list of reminders.
    pub async fn get_list_page(&self, event_id: &EventId, room_id: &RoomId) -> Result<Option<PageState>, ReminderError> {
        let conn = self.conn.clone();
        let event_id_s = event_id.to_string();
        let room_id = room_id.to_string();

        let page = conn.call(move |conn| {
            let value: Option<String> = conn.query_row(
                "SELECT value FROM message_states 
                WHERE key = ?1 AND event_id = ?2 AND room_id = ?3 
                LIMIT 1;",
                params![StateKey::Page.to_string(), &event_id_s, &room_id],

                |r| {
                    r.get(0)
                },
            ).optional()?;

            Ok(value)
        }).await?;

        /*
        let page_state = page
            .map(|s| {
                serde_json::from_str::<PageState>(&s).map_err(|e| {
                    tracing::error!("Parse error for event_id {:?}: {}", event_id, e);
                    e
                })
            })
            .transpose();
        */

        let page_state = page
            .and_then(|s| serde_json::from_str::<PageState>(&s).ok())
            .or_else(|| {
                tracing::error!("Empty or invalid page state value for event_id: {:?}", event_id);
                None
            });

        Ok(page_state)
    }

    /// Set current page and scope for the list of reminders.
    pub async fn set_list_page(&self, event_id: &EventId, room_id: &RoomId, page: &PageState) -> Result<(), ReminderError> {
        let conn = self.conn.clone();
        let event_id = event_id.to_string();
        let room_id = room_id.to_string();
        // let user_id: Option<String> = user_id.map(|id| id.to_string());
        let value = serde_json::to_string(&page).unwrap_or(String::from(""));
        
        let _ = conn.call(move |c| {
            c.execute(
                "INSERT INTO message_states (event_id, room_id, key, value, created_at) 
                VALUES (?1, ?2, ?3, ?4, ?5)
                ON CONFLICT(event_id, room_id, key) 
                DO UPDATE SET value=excluded.value, created_at=excluded.created_at;",
                params![&event_id, &room_id, StateKey::Page.to_string(), &value, &Timestamp::now().to_string()]
            )?;

            Ok(())
        }).await.map_err(|e| ReminderError::ListStateError(e))?;

        Ok(())
    }

    /// Remove PageState from the message_states.
    pub async fn remove_list_page(&self, event_id: &EventId, room_id: &RoomId) -> Result<(), ReminderError> {
        let conn = self.conn.clone();
        let event_id = event_id.to_string();
        let room_id = room_id.to_string();
        
        let _ = conn.call(move |c| {
            c.execute(
                "DELETE FROM message_states WHERE event_id = ?1 AND room_id = ?2 AND key = ?3;",
                params![&event_id, &room_id, &StateKey::Page.to_string()]
            )?;

            Ok(())
        }).await?;

        Ok(())
    }

    // == ListButtons States
    /// Remove page_buttons from the message_states with returning event_id for both of them as ListButtons.
    pub async fn get_and_delete_page_buttons(&self, event_id: &EventId, room_id: &RoomId) -> Result<Option<ListButtons>, ReminderError> {
        let conn = self.conn.clone();
        let event_id_s = event_id.to_string();
        let room_id = room_id.to_string();

        let buttons = conn.call(move |conn| {
            let value: Option<String> = conn.query_row(
                "DELETE FROM message_states WHERE event_id = ?1 AND room_id = ?2 AND key = ?3
                RETURNING value;",
                params![&event_id_s, &room_id, &StateKey::ListButtons.to_string()],

                |r| {
                    r.get(0)
                },
            ).optional()?;

            Ok(value)
        }).await?;

        let buttons_state = buttons
            .and_then(|s| serde_json::from_str::<ListButtons>(&s).ok())
            .or_else(|| {
                tracing::error!("Empty or invalid button state value for event_id: {:?}", event_id);
                None
            });

        Ok(buttons_state)
    }

    /// Set page_buttons in message_states from ListButtons for some message.
    pub async fn set_page_buttons(&self, event_id: &EventId, room_id: &RoomId, buttons: ListButtons) -> Result<(), ReminderError> {
        let conn = self.conn.clone();
        let event_id = event_id.to_string();
        let room_id = room_id.to_string();
        let value = serde_json::to_string(&buttons).unwrap_or(String::from(""));

        let _ = conn.call(move |conn| {
            conn.execute(
                "INSERT INTO message_states (event_id, room_id, key, value, created_at) 
                VALUES (?1, ?2, ?3, ?4, ?5)
                ON CONFLICT(event_id, room_id, key) 
                DO UPDATE SET value=excluded.value, created_at=excluded.created_at;",
                [&event_id, &room_id, &StateKey::ListButtons.to_string(), &value, &Timestamp::now().to_string()]
            )?;

            Ok(())
        }).await?;

        Ok(())
    }

    // Cleanup
    /// Delete by key `page` and return a count of deleted rows.
    pub async fn cleanup_page_states(&self, lifetime: &i32, limit: &i32) -> Result<usize, ReminderError> {
        let conn = self.conn.clone();
        let lifetime = lifetime.to_owned();
        let limit = limit.to_owned();
        
        let count = conn.call(move |c| {
            let query = format!("
                DELETE FROM message_states 
                WHERE event_id IN (
                    SELECT event_id FROM message_states
                    WHERE key = ?1 AND created_at < datetime('now', '-{} days')
                    ORDER BY created_at
                    LIMIT ?2
                );", lifetime);
            let count: usize = c.execute(
                &query,
                params![&StateKey::Page.to_string(), &limit]
            )?;

            Ok(count)

        }).await?;

        Ok(count)
    }

    /// Remove page_buttons from the message_states with returning event_id for both of them as ListButtons.
    pub async fn cleanup_and_get_buttons_states(&self, lifetime: &i32, limit: &i32) -> Result<Vec<RawListButtons>, ReminderError> {
        let conn = self.conn.clone();
        let lifetime = lifetime.to_owned();
        let limit = limit.to_owned();

        let buttons = conn.call(move |conn| {
            let query = format!("
                DELETE FROM message_states 
                WHERE event_id IN (
                    SELECT event_id FROM message_states
                    WHERE key = ?1 AND created_at < datetime('now', '-{} days')
                    ORDER BY created_at
                    LIMIT ?2
                )
                RETURNING room_id, value;", lifetime);
            let mut stmt = conn.prepare(&query)?;
            let mut rows = stmt.query(params![&StateKey::ListButtons.to_string(), &limit])?;

            let mut result: Vec<RawListButtons> = Vec::new();
            
            while let Some(row) = rows.next()? {
                result.push(RawListButtons {
                    room_id: row.get(0)?,
                    value: row.get(1)?,
                });
            }
            
            Ok(result)
        }).await?;

        Ok(buttons)
    }
}

/// Settings Repository.
#[derive(Clone, Debug)]
pub struct SettingRepository {
    conn: Arc<Connection>,
}

impl SettingRepository {
    pub fn new(conn: Arc<Connection>) -> Self {
        Self { conn }
    }
    /*
    /// Get all setings for the room, merged with room (bot) > user settings.
    pub async fn get_settings(&self, room_id: &RoomId, bot_id: &UserId, user_id: Option<&UserId>) -> Result<Vec<RawSetting>, SettingError> {
        let conn = self.conn.clone();
        let room_id = room_id.to_string();
        let bot_id = bot_id.to_string();

        // The query based on the presence of the user ID.
        let (statement, params) = match user_id {
            Some(u) => {
                let user_id = u.to_string();
                // Create a virtual column `is_bot`, which equals 1 
                // if the record belongs to a bot and 0 if it belongs to a user.
                // When grouping, selects the record with is_bot = 1 (the bot configuration).
                let st = "
                    SELECT key, value, user_id FROM (
                        SELECT key, value, user_id,
                                CASE WHEN user_id = ?1 THEN 1 ELSE 0 END as is_bot
                        FROM settings
                        WHERE room_id = ?2 AND (user_id = ?3 OR user_id = ?1)
                    )
                    GROUP BY key
                    HAVING is_bot = MAX(is_bot)
                    ORDER BY key
                ";
                (st, vec![bot_id, room_id, user_id])
            },
            None => {
                let st = "
                    SELECT key, value, user_id FROM (
                        SELECT key, value, user_id,
                                CASE WHEN user_id = ?1 THEN 1 ELSE 0 END as is_bot
                        FROM settings
                        WHERE room_id = ?2
                    )
                    GROUP BY key 
                    HAVING is_bot = MAX(is_bot)
                    ORDER BY key";
                (st, vec![bot_id, room_id])
            }
        };
        
        let settings = conn.call(move |conn| {
            let mut stmt = conn.prepare(statement)?;
            let mut rows = stmt.query(tokio_rusqlite::params_from_iter(params.iter()))?;

            let mut result: Vec<RawSetting> = Vec::new();
            
            while let Some(row) = rows.next()? {
                let key: String = row.get(0)?;
                let value: String = row.get(1)?;
                let user_id: String = row.get(2)?;
                
                result.push(RawSetting {
                    key,
                    value,
                    user_id
                });
            }
            
            Ok(result)
        }).await?;

        Ok(settings)
    }
    */
    /// Get room setings.
    pub async fn get_room_settings(&self, room_id: &RoomId) -> Result<Vec<RawSetting>, SettingError> {
        let conn = self.conn.clone();
        let room_id_s = room_id.to_string();
        
        let settings = conn.call(move |conn| {
            let mut stmt = conn.prepare("SELECT key, value FROM room_settings WHERE room_id = ?1 ORDER BY key;")?;
            let mut rows = stmt.query([room_id_s])?;

            let mut result: Vec<RawSetting> = Vec::new();
            
            while let Some(row) = rows.next()? {
                let key: String = row.get(0)?;
                let value: String = row.get(1)?;
                
                result.push(RawSetting {
                    key,
                    value,
                });
            }
            
            Ok(result)
        }).await?;

        Ok(settings)
    }

    /// Get user settings.
    pub async fn get_user_settings(&self, user_id: &UserId) -> Result<Vec<RawSetting>, SettingError> {
        let conn = self.conn.clone();
        let user_id_s = user_id.to_string();
        
        let settings = conn.call(move |conn| {
            let mut stmt = conn.prepare("SELECT key, value FROM user_settings WHERE user_id = ?1 ORDER BY key;")?;
            let mut rows = stmt.query([user_id_s])?;

            let mut result: Vec<RawSetting> = Vec::new();
            
            while let Some(row) = rows.next()? {
                let key: String = row.get(0)?;
                let value: String = row.get(1)?;
                
                result.push(RawSetting {
                    key,
                    value,
                });
            }
            
            Ok(result)
        }).await?;

        Ok(settings)
    }

    /// Save one setting.
    pub async fn _set_setting(&self, room_id: &RoomId, user_id: &UserId, updated_by: &UserId, key: &str, value: &str,) -> Result<(), SettingError> {
        let conn = self.conn.clone();

        let room_id = room_id.to_string();
        let user_id = user_id.to_string();
        let updated_by = updated_by.to_string();
        let key = key.to_string();
        let value = value.to_string();

        let _ = conn.call(move |c| {
            c.execute(
                "INSERT INTO settings (room_id, user_id, key, value, updated_by, updated_at) 
                VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                ON CONFLICT(room_id, user_id, key) 
                DO UPDATE SET value=excluded.value, updated_by=excluded.updated_by, updated_at=excluded.updated_at;",
                [&room_id, &user_id, &key, &value, &updated_by, &Timestamp::now().to_string()]
            )?;

            Ok(())
        }).await?;

        Ok(())
    }

    /// Save Vecs of RawSetting for the room.
    pub async fn update_room_settings(
        &self,
        room_id: &RoomId,
        settings: Vec<RawSetting>,
        updated_by: &UserId,
    ) -> Result<(), SettingError> {
        let conn = self.conn.clone();

        let room_id_s = room_id.to_string();
        let updated_by_s = updated_by.to_string();

        conn.call(move |conn| {
            let tx = conn.transaction()?;

            for setting in settings {
                tx.execute(
                    "INSERT INTO room_settings (room_id, key, value, updated_by, updated_at) 
                     VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(room_id, key) 
                     DO UPDATE SET value=excluded.value, updated_by=excluded.updated_by, updated_at=excluded.updated_at;",
                    [
                        &room_id_s,
                        &setting.key,
                        &setting.value,
                        &updated_by_s,
                        &Timestamp::now().to_string(),
                    ],
                )?;
            }

            tx.commit()?;
            Ok(())
        })
        .await?;

        Ok(())
    }

    /// Save Vecs of RawSetting for the user.
    pub async fn update_user_settings(
        &self,
        user_id: &UserId,
        settings: Vec<RawSetting>,
        updated_by: &UserId,
    ) -> Result<(), SettingError> {
        let conn = self.conn.clone();

        let user_id_s = user_id.to_string();
        let updated_by_s = updated_by.to_string();

        conn.call(move |conn| {
            let tx = conn.transaction()?;

            for setting in settings {
                tx.execute(
                    "INSERT INTO user_settings (user_id, key, value, updated_by, updated_at) 
                     VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(user_id, key) 
                     DO UPDATE SET value=excluded.value, updated_by=excluded.updated_by, updated_at=excluded.updated_at;",
                    [
                        &user_id_s,
                        &setting.key,
                        &setting.value,
                        &updated_by_s,
                        &Timestamp::now().to_string(),
                    ],
                )?;
            }

            tx.commit()?;
            Ok(())
        })
        .await?;

        Ok(())
    }
}
