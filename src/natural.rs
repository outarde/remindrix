use matrix_sdk::{
    ruma::{
        events::{
            room::{
                message::{OriginalSyncRoomMessageEvent},
            }
        }
    }
};
use anyhow::Result;
use jiff::{
    Zoned, ToSpan, Timestamp,
    civil::{DateTime as CivilDateTime, Date},
    tz::TimeZone
};
use regex::Regex;
use std::{string::ToString, str::FromStr, sync::{OnceLock, Arc}};
use croner::{Cron};

// app crates
use crate::reminder::{ReminderError, ReminderData, DelegationType, ScheduleType, DayPeriod};
use crate::context::{CommandContext, I18nManager};
use crate::messaging::{MessageReaction};

// Compile regex only once
static REMINDER_REGEX: OnceLock<Regex> = OnceLock::new();

/// Parsed data of user message for new reminder.
#[derive(Debug)]
struct ParsedReminder {
    text: String,
    year: String,
    month: String,
    day: String,
    hour: String,
    min: String,
    period: DayPeriod,
    is_auto: bool,
    schedule: Option<String>
}

/// Day options in natural language.
pub enum NaturalDay {
    Today,
    Tomorrow,
}

impl NaturalDay {
    pub fn from_str(text: &str, i18n_today: &str, i18n_tomorrow: &str) -> Option<Self> {
        if text == i18n_today {
            Some(NaturalDay::Today)
        } else if text == i18n_tomorrow {
            Some(NaturalDay::Tomorrow)
        } else {
            None
        }
    }
}

/// Time options in natural language.
enum NaturalTime {
    Morning,
    Afternoon,
    Evening,
}

impl NaturalTime {
    fn from_str(text: &str, i18n: &I18nManager) -> Option<Self> {
        if text == i18n.morning {
            Some(NaturalTime::Morning)
        } else if text == i18n.afternoon {
            Some(NaturalTime::Afternoon)
        } else if text == i18n.evening {
            Some(NaturalTime::Evening)
        } else {
            None
        }
    }
}

// ===== Natural Pipeline =====
/// Create reminder with regular expression recognition.
/// Original pipeline with base capability.
pub async fn process_natural_reminder(
    args_str: &str,
    event: OriginalSyncRoomMessageEvent,
    cmd_ctx: CommandContext,
) -> Result<(), ReminderError> {
    // Build or get built regular expression.
    let re = build_reminder_regex(&cmd_ctx.ctx, &cmd_ctx.i18n);

    // Check if regular expression found some groups.
    let caps = match re.captures(args_str) {
        Some(c) => c,
        // Send cross emoji and welcome message if none
        None => {
            cmd_ctx.msng.react(event.event_id.clone(), MessageReaction::Cross).await;
            cmd_ctx.send_welcome_message().await;

            return Ok(());
        }
    };

    // Parse input.
    let parsed_reminder_data = parse_reminder_data(&caps, &cmd_ctx)?;

    // Get schedule.
    let schedule = match parsed_reminder_data.schedule {
        Some(ref cron) => {
            let cron_all = super::parsers::parse_cron(cron)?;
            ScheduleType::Recurring(cron_all)
        },
        None => ScheduleType::Once
    };

    // Get datetime.
    let (utc_dt, civil_dt) = match schedule {
        ScheduleType::Recurring(ref cron) => super::parsers::build_cron_datetime(&cron, cmd_ctx.settings.room.room_tz.clone())?,
        ScheduleType::Once => build_datetime_utc(&parsed_reminder_data, &cmd_ctx)?
    };

    let reminder_data = ReminderData {
        room_id: cmd_ctx.room.room_id().to_owned(),
        utc_dt,
        civil_dt,
        tz: cmd_ctx.settings.room.room_tz.clone(),
        text: parsed_reminder_data.text,
        created_by: cmd_ctx.user_id.clone(),
        delegation: DelegationType::Personal,
        schedule,
    };

    // Saving.
    let reminder = cmd_ctx.reminders().save_reminder(reminder_data).await?;
    tracing::info!("Reminder {} saved", reminder.id);

    // Scheduling.
    let _ = super::reminder::schedule_reminder(cmd_ctx.ctx.clone(), reminder.clone()).await?;
        
    // Send success reaction or message to the room.
    cmd_ctx.send_reminder_success(event.clone(), &reminder, false).await;

    // Set relation and buttons below the reminder's message.
    // We would not delete the reminder if buttons are not added.
    // Even if it is recurring reminder: The reminder will trigger once; 
    // if it is not possible to add buttons again, it will be marked as missed and cancelled.
    let buttons_scheme = super::reminder::ReminderButtonsScheme {
        sent_button: false,
        cancel_button: true,
    };
    let _ = super::reminder::send_and_set_relation_and_buttons(
        &cmd_ctx,
        &reminder,
        &event.event_id,
        buttons_scheme
    ).await?;

    Ok(())
}

// ===== Parsers and Constructions Methods for Reminders =====
/// Build regular expression
fn build_reminder_regex(
    ctx: &Arc<super::BotContext>,
    i18n: &Arc<I18nManager>,
) -> &'static Regex {
    REMINDER_REGEX.get_or_init(|| {
        let mut regex_str = String::with_capacity(256); 
        
        // [^\.\-\s]{1,15} in ?P<month> can be replaced with white list of months names
        // if we do not need shortenings.
        regex_str.push_str(r"^(?i)(?:[\(\[]{1}cron:\s*(?P<cron>[a-z*@\d\s\/]*)[\)\]]{1}\s*)?+(?:(?P<datetime>(?P<day>\d{1,2})(?:\s|\.|\/|-)(?P<month>[^\.\-\s]{1,15}|\d{2})(?:\s|\.|\/|-)?(?P<year>\d{4})?)\s+|(?P<day_natural>");
        regex_str.push_str(&i18n.days.join("|"));
        regex_str.push_str(r")\s+)?");

        regex_str.push_str(r"(?:(?:(?<prep>at|");
        regex_str.push_str(&i18n.prepositions.join("|"));
        regex_str.push_str(r")\s+)?((?P<hour>\d{1,2})(?:[:.]{1}(?P<min>\d{1,2}))?\s?(?P<period>[amp.]{2,4})?|(?P<time_natural>");
        regex_str.push_str(&i18n.times.join("|"));
        regex_str.push_str(r")\s+))?+(?P<text>.+)$");
        // regex_str.push_str(r")|(?P<time_interval>(?<gap>\d{1,2})\s(?<step>minutes|hours)) ))?\s+(?P<text>.+)$");

        Regex::new(&regex_str).unwrap()
    })
}

/// Parse regex captions to ParsedReminder
fn parse_reminder_data(
    caps: &regex::Captures,
    cmd_ctx: &CommandContext,
    //bot_config: &BotConfig,
    //room_tz: &Tz,
    //i18n: &Arc<I18nManager>,
) -> Result<ParsedReminder, ReminderError> {
    // Get current date for user's timezone
    let now = Zoned::now().with_time_zone(cmd_ctx.settings.room.room_tz.clone());
    // If date is set to default
    let mut is_auto = false;

    // Schedule type
    let schedule = if let Some(c) = caps.name("cron") {
        Some(c.as_str().to_string())
    } else {
        None
    };

    // Day, month and year
    let (day, month, year) = match (caps.name("day"), caps.name("month"), caps.name("year")) {
        (Some(d), Some(m), Some(y)) => (d.as_str().to_string(), m.as_str().to_lowercase(), y.as_str().to_lowercase()),
        (Some(d), Some(m), None) => (d.as_str().to_string(), m.as_str().to_lowercase(), now.year().to_string()),
        (Some(d), None, None) => (d.as_str().to_string(), now.month().to_string(), now.year().to_string()),
        _ => {
            if let Some(d_nat) = caps.name("day_natural") {
                match parse_natural_date(d_nat.as_str(), cmd_ctx.i18n.clone(), &now.date()) {
                    Some((d, m, y)) => (d, m, y),
                    None => return Err(ReminderError::InvalidDateFormat)
                }
            } else {
                if !cmd_ctx.ctx.bot_config.remind_undated && schedule.is_none() {
                    return Err(ReminderError::NoDate);
                }

                is_auto = true;
                (now.day().to_string(), now.month().to_string(), now.year().to_string())
            }
        }
    };
    
    /*
    // Day, month and year
    let (day, month, year) = if let (Some(d), Some(m), Some(y)) = (caps.name("day"), caps.name("month"), caps.name("year")) {
        (d.as_str().to_string(), m.as_str().to_lowercase(), y.as_str().to_lowercase())
    } 
    else if let (Some(d), Some(m)) = (caps.name("day"), caps.name("month")) {
        (d.as_str().to_string(), m.as_str().to_lowercase(), now.year().to_string())
    } 
    else if let Some(d_nat) = caps.name("day_natural") {
        match parse_natural_date(d_nat.as_str(), cmd_ctx.i18n.clone(), &now.date()) {
            Some((d, m, y)) => (d, m, y),
            None => return Err(ReminderError::InvalidDateFormat)
        }
    } else {
        if !cmd_ctx.ctx.bot_config.remind_undated && schedule.is_none() {
            return Err(ReminderError::NoDate);
        }
        is_auto = true;
        (now.day().to_string(), now.month().to_string(), now.year().to_string())
    };
    */

    // Time
    let (hour, min) = if let (Some(h), Some(m)) = (caps.name("hour"), caps.name("min")) {
        (h.as_str().to_string(), m.as_str().to_string())
    } 
    else if let (Some(h), None) = (caps.name("hour"), caps.name("min") ) {
        (h.as_str().to_string(), "00".to_string())
    }
    else if let Some(t_nat) = caps.name("time_natural") {
        let natural_time = NaturalTime::from_str(&t_nat.as_str().to_lowercase(), &cmd_ctx.i18n);
        let (h, m) = match natural_time {
            Some(NaturalTime::Morning) => (cmd_ctx.settings.user.morning.hour().to_string(), cmd_ctx.settings.user.morning.minute().to_string()),
            Some(NaturalTime::Afternoon) => (cmd_ctx.settings.user.afternoon.hour().to_string(), cmd_ctx.settings.user.afternoon.minute().to_string()),
            Some(NaturalTime::Evening) => (cmd_ctx.settings.user.evening.hour().to_string(), cmd_ctx.settings.user.evening.minute().to_string()),
            None => return Err(ReminderError::InvalidTimeFormat)
        };
        (h.to_string(), m.to_string())
    } else {
        // TODO: return custom time interval
        (cmd_ctx.settings.user.default_time.hour().to_string(), cmd_ctx.settings.user.default_time.minute().to_string())
    };

    // Is time post meridiem
    let period = match caps.name("period") {
        Some(p) => {
            if p.as_str().contains('p') { DayPeriod::Pm }
            else { DayPeriod::Am }
        },
        None => DayPeriod::No
    };

    // Reminder's text
    let text = caps.name("text").ok_or(ReminderError::EmptyText)?.as_str().to_string();

    Ok(ParsedReminder { text, year, month, day, hour, min, period, is_auto, schedule })
}

/// Build final UTC DateTime for DB and validate its time in the future.
fn build_datetime_utc(
    data: &ParsedReminder, 
    cmd_ctx: &CommandContext
) -> Result<(Timestamp, CivilDateTime), ReminderError> {
    // Parse to get month number.
    let month = if let Some(m) = cmd_ctx.i18n.parse_month(data.month.as_str()) {
        m
    } else {
        return Err(ReminderError::InvalidMonth);
    };

    // Set CivilDateTime.
    let y = data.year.parse::<i16>().map_err(|_| ReminderError::InvalidDateFormat)?;
    let m = month;
    let d = data.day.parse::<i8>().map_err(|_| ReminderError::InvalidDateFormat)?;
    let hh = data.hour.parse::<i8>().map_err(|_| ReminderError::InvalidTimeFormat)?;
    let mm = data.min.parse::<i8>().map_err(|_| ReminderError::InvalidTimeFormat)?;

    // Check if time is post meridiem (pm)
    let hh = match data.period {
        DayPeriod::Pm => {
            if hh < 12 {
                hh + 12
            } else { hh }
        },
        DayPeriod::Am => {
            if hh < 12 {
                hh
            } else { 0 }
        },
        _ => hh
    };

    let civil_dt = CivilDateTime::new(y, m, d, hh, mm, 0, 0)
        .map_err(|_| ReminderError::InvalidDateTime)?;

    // Convert it to Zoned.
    let user_dt = civil_dt.to_zoned(cmd_ctx.settings.room.room_tz.clone()).map_err(|_| ReminderError::UnsafeDateTime)?;
    // let utc_dt = user_dt.with_time_zone(TimeZone::UTC);
    let utc_dt = user_dt.timestamp();

    // Checking that the time is in the future.
    let (utc_dt, civil_dt) = if utc_dt <= Timestamp::now() {
        if data.is_auto {
            let dt = user_dt.checked_add(1.days())?;
            (dt.timestamp(), dt.datetime())
        }
        else { 
            Err(ReminderError::TimeInPast(user_dt))?
        }
    } else { (utc_dt, civil_dt) };

    Ok((utc_dt, civil_dt))
}

/// Try to parse date from words "today", "tomorrow", etc
pub fn parse_natural_date(date_str: &str, i18n: Arc<I18nManager>, today: &Date) -> Option<(String, String, String)> {
    let natural_day = NaturalDay::from_str(date_str, &i18n.today, &i18n.tomorrow);
    match natural_day {
        Some(NaturalDay::Today) => Some((today.day().to_string(), today.month().to_string(), today.year().to_string())),
        Some(NaturalDay::Tomorrow) => {
            let tomorrow = today.checked_add(1.days()).ok()?;
            Some((tomorrow.day().to_string(), tomorrow.month().to_string(), tomorrow.year().to_string()))
        },
        None => None
    }
}
