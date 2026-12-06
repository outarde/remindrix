use matrix_sdk::{
    Room,
    ruma::{
        UserId, OwnedUserId, OwnedRoomId, RoomId, EventId, OwnedEventId,
        events::room::message::{RoomMessageEventContent}
    },
};
use tokio_rusqlite::{params, Connection};
use jiff::{
    Zoned, ToSpan, tz::TimeZone, Timestamp, Unit,
    civil::DateTime as CivilDateTime
};
use std::{
    str::FromStr,
    sync::Arc, 
    collections::HashMap
};
use rust_i18n::t;
use serde::{Deserialize, Serialize};
use anyhow::Result;
use strum_macros::{EnumString, Display};
use thiserror::Error;
use croner::Cron;
use tokio_cron_scheduler::{Job, JobScheduler};

use crate::context::CommandContext;
use crate::messaging::{RoomMessenger, MessageReaction};

/// British classification of time ante and post meridiem/noon (am and pm).
#[derive(Debug, PartialEq, Eq)]
pub enum DayPeriod {
    Am,
    Pm,
    No,
}

/// Structure for restoring reminders from DB.
pub struct RawReminder {
    pub id: i64,
    pub room_id: String,
    pub text: String,
    pub target_time: String,
    pub utc_time: String,
    pub tz: String,
    pub created_by: String,
    pub status: i64,
    pub target_user_id: Option<String>,
    pub delegation_kind: String,
    pub schedule_type: String,
    pub schedule: Option<String>,
}

/// Statuses of Reminder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i64)]
pub enum ReminderStatus {
    Pending = 0,
    Sent = 1,
    Missed = 2, // Reminders that were not sent and will not be sent
    Cancelled = 3,
    // Archived = 4,
}

impl From<i64> for ReminderStatus {
    fn from(value: i64) -> Self {
        match value {
            0 => ReminderStatus::Pending,
            1 => ReminderStatus::Sent,
            2 => ReminderStatus::Missed,
            3 => ReminderStatus::Cancelled,
            _ => ReminderStatus::Pending,
        }
    }
}

/// Keys of i18n for erros by thiserror.
#[derive(Debug, Error)]
pub enum ReminderError {
    #[error("error.db")] Db(#[from] tokio_rusqlite::Error),
    #[error("error.db")] DbRusqlite(#[from] tokio_rusqlite::rusqlite::Error),
    #[error("error.db")] DbCommon(String),
    
    #[error("error.month")] InvalidMonth,
    #[error("error.past-time")] TimeInPast(Zoned),
    #[error("error.time")] _InvalidTime,
    #[error("error.empty-text")] EmptyText,
    #[error("error.unsafe-datetime")] UnsafeDateTime,
    #[error("error.date-format")] InvalidDateFormat,
    #[error("error.time-format")] InvalidTimeFormat,
    #[error("error.datetime")] InvalidDateTime,
    #[error("error.no-date")] NoDate,
    #[error("error.delegation-room-format")] InvalidDelegationRoomFormat,
    #[error("error.delegation-no-room")] NoDelegatedRoom,
    #[error("error.delegation-user-format")] InvalidUserId,
    #[error("error.delegation-options")] DelegationOptions,
    #[error("tz.not-set")] TzNotSet,
    #[error("error.sent-or-cancelled")] Outdated(ReminderStatus),

    #[error("error.scheduler")] SchedulerError,
    #[error("error.invalid-schedule")] InvalidSchedule,
    #[error("error.invalid-cron-expression")] InvalidCronExpression,
    #[error("error.invalid-cron-time")] NoCronTime,
    #[error("error.unable-update-recurring-time")] UpdateRecurringTime,

    #[error("status.no-message-relation")] NoMessageRelation,
    #[error("status.same-status-already")] SameStatusAlready(i64),
    #[error("error.reminder-buttons-not-added")] ButtonsNotAdded,

    #[error("error.unsafe-datetime")] JiffError(#[from] jiff::Error), 
    #[error("error.matrix")] MatrixError(#[from] matrix_sdk::Error),
    #[error("error.matrix.id-parse")] MatrixIdParseError(#[from] matrix_sdk::IdParseError),

    #[error("error.get-room")] GetRoom,
    #[error("error.send-reminder-message")] SendReminderMessage,

    #[error("list.unknown-scope")] ListUnknownScope,
    #[error("list.unknown-order")] ListUnknownOrder,
    #[error("list.error")] ListError,
    // #[error("list.error.display-buttons")] ListButtonsError,
    #[error("list.error.save-state")] ListStateError(tokio_rusqlite::Error),
    #[error("list.error.no-state")] ListNoState,
    #[error("list.empty")] ListEmpty,
    #[error("list.empty-page")] ListEmptyPage,
    #[error("list.empty-affectionately")] ListEmptyAffectionately,
    #[error("list.ended")] ListEnded,
}

impl ReminderError {
    /// In some cases, to obtain the localized error text, 
    /// we need to pass its value, not just its name as a key by thiserror.
    pub fn to_local(&self, locale: &str) -> String {
        match self {
            ReminderError::TimeInPast(val) => {
                let date = val.strftime("%d.%m.%Y").to_string();
                let time = val.strftime("%H:%M").to_string();
                let msg = t!(self.to_string(), locale = locale, date = date, time = time);
                msg.to_string()
            },
            ReminderError::Db(error) | ReminderError::ListStateError(error) => {
                tracing::error!("{:?}", error);

                let key = self.to_string(); 
                let msg = t!(key, locale = locale);
                msg.to_string()
            },
            ReminderError::DbRusqlite(error) => {
                tracing::error!("DbRusqlite error: {:?}", error);

                let key = self.to_string(); 
                let msg = t!(key, locale = locale);
                msg.to_string()
            },
            ReminderError::DbCommon(error) => {
                tracing::error!("DbCommon error: {:?}", error);

                let key = self.to_string(); 
                let msg = t!(key, locale = locale);
                msg.to_string()
            },
            // Separate Message for each status
            ReminderError::SameStatusAlready(status) => {
                let msg = t!(format!("{}.{}", self.to_string(), status), locale = locale);
                msg.to_string()
            },
            _ => {
                let key = self.to_string(); 
                let msg = t!(key, locale = locale);
                msg.to_string()
            }
        }
    }
}

/// Reminder Structure with ReminderData.
#[derive(Debug, Clone)]
pub struct Reminder {
    pub id: i64,
    pub data: ReminderData,
    pub status: ReminderStatus,
}

/// Reminder data goes into schedule_reminder() method.
#[derive(Debug, Clone)]
pub struct ReminderData {
    pub room_id: OwnedRoomId,
    pub utc_dt: Timestamp,
    pub civil_dt: CivilDateTime,
    pub tz: TimeZone,
    pub text: String,
    pub created_by: OwnedUserId,
    pub delegation: DelegationType,
    pub schedule: ScheduleType,
}

/// Delegation data for ReminderData.
#[derive(Debug, Clone)]
pub enum DelegationType {
    Personal,
    User(OwnedUserId),
    Room
}

impl DelegationType {
    pub fn to_raw(&self) -> (&'static str, Option<String>) {
        match self {
            Self::Personal => ("personal", None),
            Self::User(user_id) => ("delegated_user", Some(user_id.to_string())),
            Self::Room => ("delegated_room", None),
        }
    }

    pub fn from_raw(delegation_kind: &str, target_user_id: Option<&str>) -> Result<Self, ReminderError> {
        match (delegation_kind, target_user_id) {
            ("personal", None) => Ok(Self::Personal),
            ("personal", Some(_)) => Err(ReminderError::DelegationOptions),
            ("delegated_user", Some(uid)) => Ok(Self::User(
                UserId::parse(uid).map_err(|_| ReminderError::InvalidUserId)?
            )),
            ("delegated_user", None) => Err(ReminderError::InvalidUserId),
            ("delegated_room", None) => Ok(Self::Room),
            ("delegated_room", Some(_)) => Err(ReminderError::DelegationOptions),
            (_other, _) => Err(ReminderError::DelegationOptions),
        }
    }
}

/// Schedule type for ReminderData.
#[derive(Debug, Clone)]
pub enum ScheduleType {
    Once,
    Recurring(Cron)
}

impl ScheduleType {
    pub fn to_raw(&self) -> (&'static str, Option<String>) {
        match self {
            Self::Once => ("once", None),
            Self::Recurring(cron) => ("recurring", Some(cron.pattern.to_string())),
        }
    }

    pub fn from_raw(kind: &str, cron: Option<&str>) -> Result<Self, ReminderError> {
        match (kind, cron) {
            ("once", None) => Ok(Self::Once),
            ("once", Some(_)) => Err(ReminderError::InvalidSchedule),
            ("recurring", Some(c)) => Ok(Self::Recurring(
                Cron::from_str(c).map_err(|_| ReminderError::InvalidCronExpression)?
            )),
            ("recurring", None) => Err(ReminderError::InvalidSchedule),
            (_other, _) => Err(ReminderError::InvalidSchedule),
        }
    }
}

// === States ===
/// Relation between the reminder and a notification message.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct _ReminderMessage {
    pub message_id: OwnedEventId,
    pub room_id: OwnedEventId,
    pub reminder_id: i64,
}
/// Raw relation between the reminder and a notification message.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct _RawReminderMessage {
    pub message_id: String,
    pub room_id: String,
    pub reminder_id: i64,
}

/// State of buttons below the reminder notification buttons.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReminderButtons {
    pub message: OwnedEventId,
    pub sent_button: Option<OwnedEventId>,
    pub cancel_button: Option<OwnedEventId>,
}

/// Raw state of ReminderButtons.
#[derive(Debug, Clone)]
pub struct RawReminderButtons {
    pub room_id: String,
    pub value: String,
}

/// A plan of which buttons will be sent.
pub struct ReminderButtonsScheme {
    pub sent_button: bool,
    pub cancel_button: bool,
}

// ===== Reminders =====
/// Schedule Reminder.
pub async fn schedule_reminder(
    ctx: Arc<super::BotContext>,
    reminder: Reminder,
) -> Result<(), ReminderError> {
    // Check if it is recurring reminder.
    if let ScheduleType::Recurring(ref cron) = reminder.data.schedule {
        if let Err(e) = schedule_cron_reminder(ctx, reminder.clone(), cron.clone()).await {
            tracing::error!(error = %e, "Recurring reminder #{} was not queued due to an scheduler error", reminder.id);
            return Err(ReminderError::SchedulerError);
        }
        else {
            return Ok(());
        }
    };

    let now = Timestamp::now();

    // Get Span.
    let span = now.until(reminder.data.utc_dt).unwrap_or(0.seconds());
    let seconds = span.total(Unit::Second).unwrap() as i64;

    if seconds <= 0 {
        tracing::error!("The reminder #{} time has already passed!", reminder.id);
        return Err(ReminderError::SchedulerError);
    }

    let std_duration = std::time::Duration::from_secs(seconds as u64);

    // Tokio.
    tokio::spawn(async move {
        tracing::info!("New reminder #{} in {} sec at {}", reminder.id, std_duration.as_secs(), reminder.data.utc_dt);
        
        // Asynchronic sleep.
        tokio::time::sleep(std_duration).await;

        // Try to get the reminder again to check whether it still needs to be sent
        let fresh_reminder = match get_scheduled_reminder(ctx.clone(), reminder.id.clone()).await {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(
                    warn = %e, 
                    "The scheduled reminder #{} will not be sent \
                    because it was marked as sent/cancelled or due to an DB error",
                    reminder.id
                );

                return Err(e);
            }
        };

        // Send the reminder.
        if let Err(e) = send_reminder(ctx.clone(), fresh_reminder).await {
            tracing::error!(error = %e, "Reminder #{} was not sent due to an error", reminder.id);
            let _ = ctx.db_ctx.reminders.update_reminder_status(reminder.id, ReminderStatus::Missed).await?;
        }

        Ok::<_, ReminderError>(())
    });

    Ok(())
}

/// Manage sending of a reminder.
async fn send_reminder(ctx: Arc<super::BotContext>, reminder: Reminder) -> Result<(), ReminderError> {
    // Try to get the room after the sleep.
    let room = try_get_room(ctx.clone(), &reminder.data.room_id, true, Some(&reminder.id)).await?;

    // Get a context.
    let cmd_ctx = CommandContext::new(get_reminder_target_user(&reminder.data), room.clone(), ctx.clone()).await;

    // Get Settings.
    // let room_settings = ctx.settings_service.load_room(&reminder.data.room_id, Some(&room)).await;

    // Message depending on whether the reminder has been delegated.
    let msg = format_reminder_text(
        &reminder.data,
        &cmd_ctx.settings.room.room_lang, // &room_settings.room_lang,
        MessageType::Notification
    );

    // Send a message.
    let _ = cmd_ctx.msng.text_md_with_event_id(&msg).await.map_err(|_| ReminderError::SendReminderMessage)?;

    // If the message was sent successfully, update the status!
    let _ = ctx.db_ctx.reminders.update_reminder_status(reminder.id, ReminderStatus::Sent).await?;

    // Remove relations and buttons.
    let messages_ids = ctx.db_ctx.reminders.remove_and_get_relations_for_ids(vec![reminder.id.clone()]).await?;
    let raw_buttons = ctx.db_ctx.reminders.remove_and_get_buttons(messages_ids).await?;
    super::list::room_reminder_buttons_remove(raw_buttons, &room).await;

    Ok(())
}

/// Type of reminder's renderation.
#[derive(Clone, Debug, EnumString, Serialize, Display)]
#[strum(serialize_all = "kebab-case")]
pub enum MessageType {
    Notification,
    DateListItem, // a temporary option, until other search groupings emerge
    SummaryItem
}

/// Return reminder message based on delegation type and message renderation type.
pub fn format_reminder_text(reminder_data: &ReminderData, locale: &str, msg_type: MessageType) -> String {
    let msg_type = msg_type.to_string();

    let date = reminder_data.civil_dt.strftime("%d.%m.%Y").to_string();
    let time = reminder_data.civil_dt.strftime("%H:%M").to_string();

    let msg = match reminder_data.schedule {
        ScheduleType::Once => {
            match reminder_data.delegation {
                DelegationType::Personal => {
                    t!(
                        format!("reminder.{}.personal", msg_type),
                        locale = locale,
                        text = reminder_data.text,
                        date = date,
                        time = time
                    )
                },
                DelegationType::User(ref user_id) => {
                    t!(
                        format!("reminder.{}.user-delegated", msg_type),
                        locale = locale,
                        to = &user_id.to_string(),
                        from = reminder_data.created_by,
                        text = reminder_data.text,
                        date = date,
                        time = time
                    )
                },
                DelegationType::Room => {
                    t!(
                        format!("reminder.{}.room-delegated", msg_type),
                        locale = locale,
                        from = reminder_data.created_by,
                        text = reminder_data.text,
                        date = date,
                        time = time
                    )
                }
            }
        },
        ScheduleType::Recurring(ref cron) => {
            // Note: Croner provides the description only in English; for other languages, 
            // we replace it with the Cron expression itself in the i18n file.
            let cron_pattern = cron.pattern.as_str();
            let cron_desc = cron.pattern.describe();

            match reminder_data.delegation {
                DelegationType::Personal => {
                    t!(
                        format!("reminder.recurring.{}.personal", msg_type),
                        locale = locale,
                        text = reminder_data.text,
                        date = date,
                        time = time,
                        cron_pattern = cron_pattern,
                        cron_desc = cron_desc
                    )
                },
                DelegationType::User(ref user_id) => {
                    t!(
                        format!("reminder.recurring.{}.user-delegated", msg_type),
                        locale = locale,
                        to = &user_id.to_string(),
                        from = reminder_data.created_by,
                        text = reminder_data.text,
                        date = date,
                        time = time,
                        cron_pattern = cron_pattern,
                        cron_desc = cron_desc
                    )
                },
                DelegationType::Room => {
                    t!(
                        format!("reminder.recurring.{}.room-delegated", msg_type),
                        locale = locale,
                        from = reminder_data.created_by,
                        text = reminder_data.text,
                        date = date,
                        time = time,
                        cron_pattern = cron_pattern,
                        cron_desc = cron_desc
                    )
                }
            }
        }
    };

    return msg.to_string()
}

/// Returns the recipient of the reminder; however, if the reminder has been delegated to a room, 
/// it returns the user who created the reminder (returning the bot would be no better).
fn get_reminder_target_user(reminder_data: &ReminderData) -> OwnedUserId {
    match reminder_data.delegation {
        DelegationType::Personal | DelegationType::Room => reminder_data.created_by.clone(),
        DelegationType::User(ref user_id) => user_id.clone()
    }
}

// ===== Recurring =====
/// Schedule Recurring Reminder.
pub async fn schedule_cron_reminder(
    ctx: Arc<super::BotContext>,
    reminder: Reminder,
    cron: Cron,
) -> anyhow::Result<()> {        
    let scheduler = JobScheduler::new().await?;
    let scheduler_job = scheduler.clone();

    let cron_pattern = parse_unix_cron_to_tokio(cron.pattern.as_str()).await?;
    
    scheduler.add(
        Job::new_async(cron_pattern, move |_uuid, mut _l| {
            let mut scheduler_clone = scheduler_job.clone();
            let cron_clone = cron.clone();
            let ctx_clone = ctx.clone();
            tracing::info!("Starting to send recurring reminder #{}...", &reminder.id);

            Box::pin(async move {
                let fresh_reminder = match get_scheduled_reminder(ctx_clone.clone(), reminder.id.clone()).await {
                    Ok(r) => r,
                    Err(e) => {
                        tracing::warn!(
                            warn = %e, 
                            "The scheduled reminder #{} will be removed from the queue \
                            because it was marked as sent/cancelled or due to an DB error",
                            reminder.id
                        );

                        match scheduler_clone.shutdown().await {
                            Ok(_) => tracing::info!("The scheduler has been stopped."),
                            Err(e) => tracing::error!(error = %e, "Scheduler stop error"),
                        }

                        return;
                    }
                };

                let _ = send_recurring_reminder(ctx_clone.clone(), fresh_reminder, cron_clone.clone()).await;
            })
        })?
    ).await?;
    
    let scheduler_clone = scheduler.clone();
    let _handle = tokio::spawn(async move { 
        if let Err(e) = scheduler_clone.start().await {
            tracing::error!(error = %e, "The scheduler failed to launch for the reminder #{} due to an error", reminder.id);
        }
    });

    Ok(())
}

/// Get actual reminder or return an error if it was removed or cancelled.
async fn get_scheduled_reminder(ctx: Arc<super::BotContext>, reminder_id: i64) -> Result<Reminder, ReminderError> {
    let raw_reminder = ctx.db_ctx.reminders.get_by_id(reminder_id).await?;
    let reminders = super::list::from_raw_reminders(ctx.clone(), vec![raw_reminder])?;
    let reminder = reminders[0].clone();

    // Check if the reminder was cancelled.
    match reminder.status {
        ReminderStatus::Cancelled | ReminderStatus::Sent => Err(ReminderError::Outdated(reminder.status)),
        _ => Ok(reminder)
    }
}

/// Manage sending of recurring reminder.
async fn send_recurring_reminder(ctx: Arc<super::BotContext>, reminder: Reminder, cron: Cron) -> Result<(), ReminderError> {
    // Try to get the room.
    let room = try_get_room(ctx.clone(), &reminder.data.room_id, true, Some(&reminder.id)).await?;

    // Get a context.
    let cmd_ctx = CommandContext::new(get_reminder_target_user(&reminder.data), room.clone(), ctx.clone()).await;

    // Message depending on whether the reminder has been delegated.
    let msg = format_reminder_text(
        &reminder.data, 
        &cmd_ctx.settings.room.room_lang,
        MessageType::Notification
    );

    // If the message was sent successfully, update the target time!
    let message_id = match cmd_ctx.msng.text_md_with_event_id(&msg).await {
        Ok(id) => {
            // Update reminder's target time.
            // We do not use ReminderError::UpdateRecurringTime behavior here
            // because as long as Cron-scheduler is working, let it keep working
            if let Err(e) = update_recurring_time(ctx.clone(), reminder.id.clone(), &cron, cmd_ctx.settings.room.room_tz.clone()).await {
                tracing::error!(
                    error = %e,
                    "Failed to get or update target time for recurring reminder #{}. The reminder will repeat until the bot is restarted",
                    reminder.id
                );
            }
            /*
            let Ok((utc_dt, civil_dt)) = super::natural::build_cron_datetime(&cron, room_settings.room_tz.clone()).await else { return };
            
            if let Err(e) = ctx.db_ctx.reminders.update_reminder_time(reminder.id, utc_dt.clone(), civil_dt).await {
                tracing::error!("Failed to update target time for recurring reminder: {:?}", e);
            }
            */
            
            tracing::info!(
                "Recurring reminder #{} was sent on the CRON schedule {} and has been rescheduled",
                reminder.id,
                cron.pattern.as_str()
            );

            id
        }
        Err(e) => {
            tracing::error!(error = %e, "Reminder #{} was not sent due to an error", reminder.id);
            let _ = ctx.db_ctx.reminders.update_reminder_status(reminder.id, ReminderStatus::Missed).await;

            return Err(ReminderError::SendReminderMessage);
        }
    };

    // Save the link between the reminder and the message.
    // Stop all future reminders if an error occurs, 
    // __since there will be no button available to disable them__.
    let buttons_scheme = ReminderButtonsScheme {
        sent_button: true,
        cancel_button: false,
    };
    if let Err(e) = send_and_set_relation_and_buttons(&cmd_ctx, &reminder, &message_id, buttons_scheme).await {
        let msg = t!(e.to_string(), locale = &cmd_ctx.settings.room.room_lang);
        let _ = cmd_ctx.msng.text_md(&msg).await;

        let _ = ctx.db_ctx.reminders.update_reminder_status(reminder.id, ReminderStatus::Missed).await;
        return Err(e);
    }

    Ok(())
}

/// Save relation between the reminder and the message and send buttons below the message.
pub async fn send_and_set_relation_and_buttons(
    cmd_ctx: &CommandContext,
    reminder: &Reminder,
    message_id: &EventId,
    buttons_scheme: ReminderButtonsScheme,
) -> Result<(), ReminderError> {
    // Save relation.
    let _ = cmd_ctx.ctx.db_ctx.reminders.set_reminder_message(
        message_id,
        &reminder.data.room_id,
        reminder.id.clone()
        // ReminderMessage {message_id, reminder.data.room_id, reminder_id: reminder.id.clone()}
    ).await.map_err(|e| {
        tracing::error!("SQLite error in set_reminder_message: {:?}", e);
        ReminderError::NoMessageRelation
    })?;

    // Send buttons in a chat.
    let buttons = send_message_buttons(&cmd_ctx, &message_id, buttons_scheme).await?;

    // Mute DB error because storing data about the button is only necessary for deleting the button
    if let Err(e) = cmd_ctx.ctx.db_ctx.reminders.set_reminder_buttons(
        &message_id,
        &reminder.data.room_id,
        buttons
    ).await {
        tracing::error!("{:?}", e);
    }

    tracing::info!("The reminder #{} was linked to a message and buttons", reminder.id);

    Ok(())
}

pub async fn send_message_buttons(
    cmd_ctx: &CommandContext,
    message_id: &EventId,
    buttons_scheme: ReminderButtonsScheme,
) -> Result<ReminderButtons, ReminderError> {
    // Experimanetal:
    /*
    // ButtonsScheme {sent_button: Option<MessageReaction>, ...}
    let buttons_vec: Vec<OwnedEventId> = buttons_scheme
        .iter()
        .map(|b| {
            cmd_ctx.msng
            .react_with_event_id(message_id.to_owned(), b)
            .await
            .map_err(|_| ReminderError::ButtonsNotAdded)?
        }).collect();
    */

    // Send button in a chat.
    let sent_button = if buttons_scheme.sent_button {
        Some(cmd_ctx.msng
            .react_with_event_id(message_id.to_owned(), MessageReaction::Done)
            .await
            .map_err(|_| ReminderError::ButtonsNotAdded)?)
    } else { None };

    let cancel_button = if buttons_scheme.cancel_button && cmd_ctx.bot_config().send_cancel_button {
        Some(cmd_ctx.msng
            .react_with_event_id(message_id.to_owned(), MessageReaction::Cancellation)
            .await
            .map_err(|_| ReminderError::ButtonsNotAdded)?)
    } else { None };
    
    // Store buttons to cleanup them later.
    let buttons = ReminderButtons {
        message: message_id.to_owned(),
        sent_button,
        cancel_button,
    };

    Ok(buttons)
}

/// Set next target time based on the cron pattern.
async fn update_recurring_time(ctx: Arc<super::BotContext>, id: i64, cron: &Cron, tz: TimeZone) -> Result<(), ReminderError> {    
    let (utc_dt, civil_dt) = super::parsers::build_cron_datetime(cron, tz.clone())?;
    ctx.db_ctx.reminders.update_reminder_time(id, utc_dt, civil_dt).await?;

    Ok(())
}

// ===== Restore =====
/// Restores all future (or missed) reminders from the database.
pub async fn restore_reminders(ctx: Arc<super::BotContext>) -> anyhow::Result<()> {
    // Get reminders
    let raw_reminders = ctx.db_ctx.reminders.get_by_status(ReminderStatus::Pending).await?;

    // Make a Vec for reminders.
    let reminders = super::list::from_raw_reminders(ctx.clone(), raw_reminders)?;

    // HashMap for missed reminders
    let mut missed_by_room: HashMap<OwnedRoomId, Vec<Reminder>> = HashMap::new();
    let mut missed_by_room_recurring: HashMap<OwnedRoomId, Vec<Reminder>> = HashMap::new();
    let len = reminders.len();

    // Distribute reminders into scheduled and missed ones.
    for reminder in reminders {
        // In the future, not missed.
        if reminder.data.utc_dt > Timestamp::now() {
            let _ = schedule_reminder(
                ctx.clone(), 
                reminder.clone()
            ).await;
        // In the past, missed.
        } else {
            match reminder.data.schedule {
                ScheduleType::Once => {
                    missed_by_room
                        .entry(reminder.data.room_id.clone())
                        .or_default()
                        .push(reminder);
                }
                ScheduleType::Recurring(ref cron) => {
                    missed_by_room_recurring
                        .entry(reminder.data.room_id.clone())
                        .or_default()
                        .push(reminder);
                }
            }
        }
    }

    let missed_len = missed_by_room.len();
    let missed_recurring_len = missed_by_room_recurring.len();

    tracing::info!("Restored reminders: {}", len - missed_len - missed_recurring_len);

    // If we have missed reminders in HashMap
    if missed_len == 0 && missed_recurring_len == 0 {
        tracing::info!("No missed reminders");
        return Ok(());
    }

    tracing::info!(
        "Sending a summary for {} missed reminders and for {} missed recurring reminders that will be sent next time",
        missed_len, 
        missed_recurring_len
    );
    summary_missed(ctx.clone(), missed_by_room).await?;
    summary_missed_recurring(ctx.clone(), missed_by_room_recurring).await?;

    Ok(())
}

/// Sending a summary of missed reminders for each room. 
/// Currently, this is only needed if the bot was offline and unable to send reminders.
async fn summary_missed(
    ctx: Arc<super::BotContext>,
    missed_by_room: HashMap<OwnedRoomId, Vec<Reminder>>
) -> anyhow::Result<()> {
    for (room_id, reminders) in missed_by_room {
        let ctx_clone = ctx.clone();

        tokio::spawn(async move {
            let room = try_get_room(ctx_clone.clone(), &room_id, true, None).await?;
            let room_settings = ctx_clone.settings_service.load_room(&room_id, None).await;

            // Sorting by time and combining into a summary, can also be numbered.
            let mut sorted = reminders.clone();
            sorted.sort_by_key(|r| r.data.civil_dt);

            let summary = sorted
                .iter()
                .map(|r| {
                    let item = format_reminder_text(
                        &r.data,
                        room_settings.room_lang.as_ref(), 
                        MessageType::SummaryItem
                    );
                    item
                    /*
                    let date = r.data.civil_dt.strftime("%d.%m.%Y").to_string();
                    let time = r.data.civil_dt.strftime("%H:%M").to_string();
                    let sum = t!(
                        "reminder.summary-item", 
                        locale = room_settings.room_lang.as_ref(), 
                        text = r.data.text, 
                        date = date, 
                        time = time
                    );
                    sum
                    */
                })
                .collect::<String>();

            // Prepare a final summary message.
            let message = t!(
                "reminder.missed", 
                locale = room_settings.room_lang.as_ref(), 
                sum = summary
            );

            // Sent.
            let _ = room.send(RoomMessageEventContent::text_markdown(message)).await.map_err(|_| {
                ReminderError::SendReminderMessage
            })?;
            
            let ids: Vec<i64> = reminders.iter().map(|r| r.id).collect();
            tracing::info!("Missed reminders #{:?} has been sent to the room", ids);
            
            // Update statuses for sent reminders.
            let _ = ctx_clone.db_ctx.reminders.update_reminders_status(ids, ReminderStatus::Missed).await?;

            Ok::<_, anyhow::Error>(())
        });
    }

    Ok(())
}

/// Sending a summary of missed recurring reminders for each room and queue up them again.
async fn summary_missed_recurring(
    ctx: Arc<super::BotContext>,
    missed_by_room: HashMap<OwnedRoomId, Vec<Reminder>>
) -> anyhow::Result<()> {
    for (room_id, reminders) in missed_by_room {
        let ctx_clone = ctx.clone();

        tokio::spawn(async move {
            let room = try_get_room(ctx_clone.clone(), &room_id, true, None).await?;
            let room_settings = ctx_clone.settings_service.load_room(&room_id, None).await;

            // Sorting by time and combining into a summary, can also be numbered.
            let mut sorted = reminders.clone();
            sorted.sort_by_key(|r| r.data.civil_dt);

            let summary = sorted
                .iter()
                .map_while(|r| {
                    let item = format_reminder_text(
                        &r.data,
                        room_settings.room_lang.as_ref(), 
                        MessageType::SummaryItem
                    );
                    Some(item)

                    /*
                    let date = r.data.civil_dt.strftime("%d.%m.%Y").to_string();
                    let time = r.data.civil_dt.strftime("%H:%M").to_string();

                    let ScheduleType::Recurring(ref cron) = r.data.schedule else { return None };
                    /*
                    let today = Zoned::now().with_time_zone(room_settings.room_tz.clone());
                    let next = match cron.find_next_occurrence(&today, true) {
                        Ok(t) => t,
                        Err(_) => {
                            tracing::error!("Could not find the next occurrence time for the Cron expression for reminder #{}. Use today", r.id);
                            today
                        }
                    };
                    */

                    /*
                    let next = match super::natural::build_cron_datetime(&cron, room_settings.room_tz.clone()) {
                        Ok((_, civil)) => civil.strftime("%d.%m.%Y %H:%M").to_string(),
                        Err(e) => String::from("Could not find the next occurrence time for the Cron expression")
                    };
                    */

                    let sum = t!(
                        "reminder.summary-item.recurring", 
                        locale = room_settings.room_lang.as_ref(), 
                        text = r.data.text, 
                        date = date, 
                        time = time,
                        cron = cron.pattern.as_str(),
                        cron_desc = cron.describe(),
                        // next = next,
                        // next = next.strftime("%d.%m.%Y %H:%M").to_string()
                    );
                    Some(sum)
                    */
                })
                .collect::<String>();

            // Prepare a final summary message.
            let message = t!(
                "reminder.missed-recurring", 
                locale = room_settings.room_lang.as_ref(), 
                sum = summary
            );

            // Send the summary.
            let _ = room.send(RoomMessageEventContent::text_markdown(message)).await.map_err(|_| {
                ReminderError::SendReminderMessage
            })?;
            
            let ids: Vec<i64> = reminders.iter().map(|r| r.id).collect();
            tracing::info!("
                Missed recurring reminders #{:?} has been sent in a summary and will be queued for the next \
                target time",
                ids
            );

            // Set new target times and schedule recurring reminders again.
            let mut ids: Vec<i64> = Vec::new();
            
            for reminder in &reminders {
                // Update reminder's target time to prevent new summary after bot reloading
                let ScheduleType::Recurring(ref cron) = reminder.data.schedule else { continue };
                
                // Mark as missed, send an error and go to the next reminder if time was not updated.
                // Err(e) = ReminderError::NoCronTime or ::TimeInPast or ::Db
                if let Err(e) = update_recurring_time(
                    ctx_clone.clone(),
                    reminder.id.clone(),
                    &cron, 
                    room_settings.room_tz.clone()
                ).await {
                    tracing::error!(
                        error = %e,
                        "Failed to get or update target time for recurring reminder #{}. The reminder \
                        will be marked as missed and will not be sent to the queue",
                        reminder.id
                    );
                    
                    // Discard it (mark as missed) to prevent its appearance each bot reloading
                    let _ = ctx_clone
                        .db_ctx
                        .reminders
                        .update_reminder_status(reminder.id.clone(), ReminderStatus::Missed)
                        .await;

                    let msg = t!(
                        ReminderError::UpdateRecurringTime.to_string(),
                        locale = room_settings.room_lang.as_ref(),
                        id = reminder.id,
                        text = reminder.data.text
                    );
                    let _ = room.send(RoomMessageEventContent::text_markdown(msg)).await;

                    continue;
                }

                // Schedule it.
                let _ = schedule_reminder(
                    ctx_clone.clone(), 
                    reminder.clone(),
                ).await;

                ids.push(reminder.id);
            }

            Ok::<_, anyhow::Error>(())
        });
    }

    Ok(())
}

// ===== Service =====
/// Get a room by its ID. If this is not possible, 
/// it marks all reminders in that room - or just reminder_id if it is Some - as missed.
async fn try_get_room(
    ctx: Arc<super::BotContext>,
    room_id: &RoomId, 
    update_status: bool,
    reminder_id: Option<&i64>
) -> Result<Room, ReminderError> {
    match ctx.client.get_room(room_id) {
        Some(r) => Ok(r),
        // If the room is unavailable, we mark one reminder or all reminders in the room as missed 
        // so they do not load every time the bot restarts.
        None => {
            tracing::warn!("The room {} was not accessible to the bot", &room_id);
            if update_status {
                // One reminder
                match reminder_id{
                    Some(id) => {
                        if let Ok(_) = ctx.db_ctx.reminders.update_reminder_status(id.clone(), ReminderStatus::Missed).await {
                            tracing::info!("
                                Reminder #{} status have been updated to missed \
                                due to a lack of access to its room",
                                id
                            );
                        }
                    },
                    // All reminders in the room
                    None => {
                        if let Ok(_) = ctx.db_ctx.reminders.update_reminder_status_by_room(&room_id, ReminderStatus::Missed).await {
                            tracing::info!("
                                All statuses for the room have been updated to missed \
                                due to a lack of access to the room
                            ");
                        }
                    }
                }
            }

            Err(ReminderError::GetRoom)
        }
    }
}

/// Check if reminder time as string can be parsed. Used in the cli.rs.
pub fn is_time_valid(time_str: &str) -> bool {
    let parts: Vec<&str> = time_str.split(':').collect();
    if parts.len() != 2 { return false; }
    let h = parts[0].parse::<u8>().unwrap_or(99);
    let m = parts[1].parse::<u8>().unwrap_or(99);
    h < 24 && m < 60
}

/// Add seconds to the cron pattern, as the scheduler crate requires it.
async fn parse_unix_cron_to_tokio(cron_pattern: &str) -> Result<String> {
    let parts: Vec<&str> = cron_pattern.split_whitespace().collect();
    
    Ok(if parts.len() == 5 {
        format!("0 {}", parts.join(" "))
    }
    else {
        cron_pattern.to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_time_valid() {
        assert_eq!(is_time_valid("24:00"), false);
    }
}
