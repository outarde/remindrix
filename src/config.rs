use tokio::fs;
use std::{
    fs as std_fs, 
    path::PathBuf
};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tracing::{info, warn, error};

/// Default language for bot messages.
pub const DEFAULT_LANG: &str = "en";
/// Default bot command for new reminder.
pub const DEFAULT_COMMAND: &str = "remind";
/// Default command for the list of reminders.
pub const DEFAULT_LIST_COMMAND: &str = "list";
/// Default timezone.
pub const DEFAULT_TZ: &str = "Europe/Paris";
/// Default bot settings command.
pub const DEFAULT_SETTINGS_COMMAND: &str = "settings";
/// Default times
pub const DEFAULT_TIME: &str = "10:00";
pub const DEFAULT_MORNING_TIME: &str = "09:00";
pub const DEFAULT_AFTERNOON_TIME: &str = "14:00";
pub const DEFAULT_EVENING_TIME: &str = "19:00";
/// Default lists size
pub const DEFAULT_LIST_SIZE: i32 = 30;


/// Config for AppContext
#[derive(Debug, Deserialize)]
pub struct AppConfig {
    pub auth: MatrixConfig,
    pub recovery: Option<RecoveryConfig>,
    pub bot: BotConfig,
}

/// Config for matrix server authentication
#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub struct MatrixConfig {
    pub homeserver: Option<String>,
    pub username: Option<String>,
    pub password: Option<String>,
    pub token: Option<String>,
    pub device: Option<String>,
    pub recovery: Option<String>,
}

/// Recovery for account
#[derive(Debug, Serialize, Deserialize)]
pub struct RecoveryConfig {
    pub recovery_key: String,
    pub created_at: String,
}

/// Bot config
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub struct BotConfig {
    #[serde(default = "BotConfig::default_lang")]
    pub lang: String,
    #[serde(default = "BotConfig::default_remind_command")]
    pub remind_commands: Vec<String>,
    #[serde(default = "BotConfig::default_list_command")]
    pub list_commands: Vec<String>,
    #[serde(default = "BotConfig::default_settings_command")]
    pub settings_commands: Vec<String>,

    #[serde(default = "BotConfig::default_on_command")]
    pub on_command: bool,
    #[serde(default = "BotConfig::default_on_command_group")]
    pub on_command_group: bool,
    #[serde(default = "BotConfig::default_on_mention")]
    pub on_mention: bool,

    #[serde(default = "BotConfig::default_quick_remind")]
    pub quick_remind: bool,
    #[serde(default = "BotConfig::default_remind_undated")]
    pub remind_undated: bool,

    #[serde(default = "BotConfig::default_send_reactions")]
    pub send_reactions: bool,
    #[serde(default = "BotConfig::default_send_digits_reactions")]
    pub send_digits_reactions: bool,

    #[serde(default = "BotConfig::default_tz")]
    pub tz: String,
    #[serde(default = "BotConfig::default_time")]
    pub default_time: String,
    #[serde(default = "BotConfig::default_morning_time")]
    pub morning: String,
    #[serde(default = "BotConfig::default_afternoon_time")]
    pub afternoon: String,
    #[serde(default = "BotConfig::default_evening_time")]
    pub evening: String,

    #[serde(default = "BotConfig::default_list_size")]
    pub list_size: i32,
    #[serde(default = "BotConfig::messages_for_pages")]
    pub messages_for_pages: bool,
    #[serde(default = "BotConfig::thread_for_pages")]
    pub thread_for_pages: bool,

    #[serde(default = "BotConfig::send_cancel_button")]
    pub send_cancel_button: bool,
    #[serde(default = "BotConfig::strikethrough_marked_sent")]
    pub strikethrough_marked_sent: bool,

    // If the "strict" mode is defined in the config, then 
    // any settings will be saved under the bot ID, 
    // in fact all settings will be tied only to rooms.
    // The mode should be implemented only if we warn that when it is disabled,
    // you will need to delete all bot settings - 
    // otherwise user settings will always overlap old bot settings. 
    // Or another implementation of the mode: when it is disabled, we simply change the logic 
    // retrieving settings from the database for the priority of the user, not the bot. 
    // To do this, you don’t even have to change the database, but simply move the arguments 
    // user_id and bot_id are swapped in "non-strict" mode, so that the user ID 
    // was perceived as a bot ID with high priority.
    // That is, three modes: user settings priority, bot priority, bot only. 

    // #[serde(default = "BotConfig::default_strict_settings")]
    // pub strict_settings: bool,
}

impl BotConfig {
    fn default_lang() -> String {
        DEFAULT_LANG.into()
    }
    fn default_on_command() -> bool {
        true
    }
    fn default_on_command_group() -> bool {
        true
    }
    fn default_on_mention() -> bool {
        false
    }
    fn default_quick_remind() -> bool {
        false
    }
    fn default_remind_undated() -> bool {
        false
    }
    fn default_send_reactions() -> bool {
        true
    }
    fn default_send_digits_reactions() -> bool {
        true
    }
    fn default_remind_command() -> Vec<String> {
        vec![DEFAULT_COMMAND.to_string()]
        // let mut map = HashMap::new();

        // for serde_yaml_ng::Value type: HashMap<String, serde_yaml_ng::Value>
        // map.insert("remind".to_string(), vec![serde_yaml_ng::Value::String(DEFAULT_COMMAND.to_string())].into());

        // map.insert("remind".to_string(), vec![DEFAULT_COMMAND.to_string()]);
        // map.insert("list".to_string(), vec![DEFAULT_LIST_COMMAND.to_string()]);
        // map.insert("tz".to_string(), vec![DEFAULT_TIMEZONE_COMMAND.to_string()]);
        // map
    }
    fn default_list_command() -> Vec<String> {
        vec![DEFAULT_LIST_COMMAND.to_string()]
    }
    fn default_tz() -> String {
        DEFAULT_TZ.into()
    }
    fn default_settings_command() -> Vec<String> {
        vec![DEFAULT_SETTINGS_COMMAND.to_string()]
    }
    fn default_time() -> String {
        DEFAULT_TIME.into()
    }
    fn default_morning_time() -> String {
        DEFAULT_MORNING_TIME.into()
    }
    fn default_afternoon_time() -> String {
        DEFAULT_AFTERNOON_TIME.into()
    }
    fn default_evening_time() -> String {
        DEFAULT_EVENING_TIME.into()
    }
    fn default_list_size() -> i32 {
        DEFAULT_LIST_SIZE
    }
    fn messages_for_pages() -> bool {
        false
    }
    fn thread_for_pages() -> bool {
        false
    }
    fn send_cancel_button() -> bool {
        true
    }
    fn strikethrough_marked_sent() -> bool {
        false
    }

    /// Create config.yaml from config variable
    pub fn save_setup(&self, overwrite: bool, data_dir: &PathBuf, config: Option<BotConfig>) -> anyhow::Result<()> {
        let yaml_path = data_dir.join("config.yaml");
        if yaml_path.exists() && !overwrite {
            warn!("Configuration file already exists at {}", yaml_path.display());
            return Ok(());
        }

        let yaml_str = if let Some(c) = config {
            serde_yaml_ng::to_string(&c).context("Failed to serialize bot config")?
        }
        else {
            serde_yaml_ng::to_string(&self).context("Failed to serialize bot config")?
        };

        std_fs::write(&yaml_path, yaml_str)?;

        info!(file = %yaml_path.display(), "The data has been written to config.yaml.");

        Ok(())
    }
}

impl AppConfig {
    pub async fn load(data_dir: &PathBuf) -> Result<Self> {
        //dotenvy::dotenv().ok();

        // .env
        let auth: MatrixConfig = envy::prefixed("MATRIX_")
            .from_env()
            .map_err(|e| anyhow::anyhow!("Environment error: {}", e))?;

        // recovery.json
        // let data_dir = dirs::data_dir().context("No data_dir directory found")?.join(super::APP_FOLDER);
        let recovery_file = data_dir.join("recovery.json");

        let recovery = if recovery_file.exists() {
            let serialized = fs::read_to_string(&recovery_file).await
                .context("Error reading recovery.json")?;
            let data: RecoveryConfig = serde_json::from_str(&serialized)
                .context("File recovery.json has invalid JSON")?;
            Some(data)
        } else {
            None
        };

        // config.yaml or .env
        // yaml and yml files are supported
        let yaml_path = data_dir.join("config.yaml");
        let yml_path = data_dir.join("config.yml");
        let config_path = if yaml_path.exists() {
            Some(yaml_path)
        } else if yml_path.exists() {
            Some(yml_path)
        } else {
            None
        };
        
        let bot: BotConfig = if let Some(path) = config_path {
            let yaml_str = fs::read_to_string(&path).await
                .with_context(|| format!("Error reading {}", path.display()))?;
            
            match serde_yaml_ng::from_str::<BotConfig>(&yaml_str) {
                Ok(config) => {
                    info!(file = %path.display(), "Successfully loaded bot configuration");
                    config
                },
                Err(e) => {
                    error!(error = %e, "Failed to parse YAML config. Falling back to .env");
                    envy::prefixed("BOT_")
                        .from_env()
                        .map_err(|e| anyhow::anyhow!("Environment error: {}", e))?
                }
            }
        } else {
            warn!("No config.yaml or config.yml found, using .env variables");
            envy::prefixed("BOT_")
                .from_env()
                .map_err(|e| anyhow::anyhow!("Environment error: {}", e))?
        };

        // Check some values
        // Times
        check_times(vec![&bot.default_time, &bot.morning, &bot.afternoon, &bot.evening])?;
        tracing::info!("Default times are valid");

        super::settings_service::SettingsService::parse_optional_tz(Some(bot.tz.clone()))
            .ok_or(anyhow::anyhow!("The time zone in config.yaml has an invalid format: {}", bot.tz))?;
        tracing::info!("Default time zone is valid");

        Ok(Self { auth, recovery, bot })
    }
}

/// Just checks if string slices have valid time format via method in the reminder.rs module.
fn check_times(times: Vec<&str>) -> anyhow::Result<()> {
    for t in times {
        if !super::reminder::is_time_valid(t) {
            return Err(anyhow::anyhow!("Defaul time {} has an invalid format", t));
        }
    }
    Ok(())
}
