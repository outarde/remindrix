<p align="center">
	<img src="docs/assets/logo.png" alt="Logo" width="400px">
</p>
<p align="center">
	<i>
		Logo credits:  <a href="https://www.flaticon.com/free-stickers/alarm-clock" title="alarm clock stickers">Alarm clock stickers created by Stickers - Flaticon</a>
	</i>
</p>
<br>

[![GitHub License](https://img.shields.io/github/license/outarde/remindrix)](https://github.com/outarde/remindrix/blob/main/LICENSE) [![GitHub Actions Workflow Status](https://img.shields.io/github/actions/workflow/status/outarde/remindrix/docker-publish.yml)](https://github.com/outarde/remindrix/actions) [![GitHub Tag](https://img.shields.io/github/v/tag/outarde/remindrix)](https://github.com/outarde/remindrix/releases) [![GitHub commit activity](https://img.shields.io/github/commit-activity/m/outarde/remindrix)](https://github.com/outarde/remindrix/commits/main/)

# Remindrix
A chatbot for reminders on Matrix servers focused on multilingual support and user experience. Schedule reminders on the go in personal or group rooms - Remindrix serves as your smart, quiet assistant.
## Key Features
- ⏲️ Create reminders with the `/remind` command or without it.
- 📅 Set natural language reminders with customizable default times.
- 🌐 Individual time zones for rooms.
- 🔤 Multilingual support both for commands and responses, with the capability to upload your own translations.
- 📋 Send a summary of missed reminders in each room.
- 🎹 Customizable command aliases, calling the bot without a command for quick reminders, and mentioning the bot in group chats to activate it.
- 👩‍💻 "Pro" or CLI mode with flags for date, time, interval, and reminder delegation to other room.
- 🔁 Cron syntax for recurring reminders.
## Matrix Account Features
- Login to the bot's Matrix account with a password and token, automatic device verification and backup if this is the first device for the account, and receiving a recovery key
- Manual verification with a recovery key if the bot account has been logged in to before, and backup enabled via the command line (CLI)
- Verification of other devices on which the bot is authorized
- Reset all verification settings with the ability to save or delete the backup and receive a new recovery key

## Screenshots
<table>
  <tr>
	  <td>
		  <img src="docs/assets/UI-Welcome-Dark.jpg" alt="First message" width="200px">
	  </td>
	  <td>
		  <img src="docs/assets/UI-interaction-dark.png" alt="Interacting with the bot" width="200px">
	  </td>
	  <td>
		  <img src="docs/assets/UI-List1-Dark.jpg" alt="New reminder notification in chats list" width="200px">
	  </td>
	  <td>
		  <img src="docs/assets/UI-List2-Dark.jpg" alt="Missed reminders notification in chats list" width="200px">
	  </td>
    <td>
      <img src="docs/assets/UI-Tz-Dark.jpg" alt="Setting a room's time zone via chat" width="200px">
    </td>
    <td>
      <img src="docs/assets/UI-ReminderListNoHelp-Dark.jpg" alt="Viewing a list of reminders with navigation buttons" width="200px">
    </td>
  </tr>
  <tr>
    <td>
      <p align="center"><i>Welcome message</i></p>
    </td>
    <td>
      <p align="center"><i>Interacting with bot responses as reactions (digits are time until)</i></p>
    </td>
    <td>
      <p align="center"><i>New reminder</i></p>
    </td>
    <td>
      <p align="center"><I>Notification with summary of missed reminders</i></p>
    </td>
    <td>
      <p align="center"><i>Setting a room's time zone</i></p>
    </td>
    <td>
      <p align="center"><i>A list of reminders with reaction-buttons for navigating through the pages</i></p>
    </td>
  </tr>
</table>

## Quick Start
### Docker Run
```
docker run -d --name remindrix --restart unless-stopped \
  -v remindrix:/app/data/remindrix \
  -e MATRIX_HOMESERVER=homeserver-url \
  -e MATRIX_TOKEN=your-token \
  ghcr.io/outarde/remindrix:latest
```
### Docker Compose
For more persistent setup use [docker-compose.yml](https://github.com/outarde/remindrix/blob/main/docker/docker-compose.yml).

Set the environment variables as shown in [example.env](https://github.com/outarde/remindrix/blob/main/docker/example.env):
1. `MATRIX_HOMESERVER` — Matrix homeserver address.
2. `MATRIX_USERNAME` and `MATRIX_PASSWORD` — bot's username and password. Create a user via Matrix Authentication Service (MAS): `docker exec matrix-auth mas-cli manage register-user USERNAME --password PASSWORD`.
3. `MATRIX_TOKEN` — specify this variable when authenticating via token rather than username and password.

> [!IMPORTANT]
>  Make sure the bot's data folder `/app/data` is bound to the host in `volumes` section. Otherwise, the bot will create a new session each time it's started.

### Optional Configuration
Language and other additional settings are stored in a `config.yml` file in a folder or volume that you have bound to the `/app/data/remindrix` folder inside the container. Use [config.example.yml](https://github.com/outarde/remindrix/blob/main/docker/config.example.yml) as a starting point. 

#### Available Languages
`en` English 🇬🇧, `de` German 🇩🇪, `fr` French 🇫🇷, `it` Italian 🇮🇹, `es` Spanish 🇪🇸, `sv` Swedish, aka IKEAish 🇸🇪, `pl` Polish 🇵🇱, `cs` Czech 🇨🇿, `fi` Finnish 🇫🇮, `ja` Japanese 🇯🇵,  `zh` Chinese Simplified 🇨🇳, `ru` Russian 🇷🇺, `uk` Ukrainian 🇺🇦.

You can also upload your [custom translation](https://github.com/outarde/remindrix/blob/main/docs/configuration.md#using-a-custom-translation-file).

## Usage
### Start a Chat
Create a conversation with the bot or add it to a room. Send the `/remind`, `!remind` or command in your chosen language to get help:
> I am a reminder bot. Send: `/remind` and the date, time and reminder text on the same line. For example: `/remind 19.08.2026 20:03 your reminder`.
>
> **📅 Date**
> - `19.08.2026`, `19/08/2026`, `19-08`
> - `19 August`, `19 aug`
> - `today`, `tomorrow`
> 
> **🕐 Time**
> - `20:03`, `20.03`, `at 20:03`, `8 p.m.`
> - `morning`, `afternoon`, `evening`
> 
> If you do not specify the time, the reminder will come at `09:00`.
> 
> **⚙️ Commands**
>
> Put `/` or `!` at the beginning.
> - `remind` - create a reminder
> - `settings` - bot settings, including time zone
> - `list` - list of reminders
> - `remind --help` - print help for Pro mode

## Feature Roadmap
#### Reminders Preferences:
- [x] Optional activation of the bot without a command
- [x] Optional requirement to mention the bot in group chats
- [x] Time zone settings
- [x] Individual user settings
#### Commands:
- [x] Alternative text for the bot activation command
- [x] Bot’s replies via reactions
- [x] Delegation of reminders
- [x] Sending a list of reminders
- [x] Recurring reminders
- [x] [Reaction-buttons](https://github.com/outarde/remindrix/blob/main/docs/usage.md#reaction-buttons)
#### Language and Translation:
- [x] Adding languages
- [x] Upload your own translation
- [x] Pro/CLI mode
- [ ] More advanced parsing of reminder date and time from user messages
#### Other:
- [ ] Database cleanup settings
- [ ] Alarm mode
- [ ] Contribution docs
- [ ] Learn to not be late

## Alternatives
#### 🐍 [matrix-reminder-bot](https://github.com/anoadragon453/matrix-reminder-bot) by **anoadragon**

Pros:
- Boasts extensive reminder functionality, including recurring reminders and alarm-style reminders with notifications.
- Supports natural language date and time recognition with virtually no limitations.

Cons:
- Built using the `matrix-nio` framework, which does not support retrieving cross-signing keys or room key backups. In other words, bot device verification likely fails, requiring a fresh account with a single device. I was unable to even launch the bot on my server using the Matrix Authentication System (MAS).
- Supports only English.
- Lacks time zone support.
- Lacks user-specific settings and offers limited configuration via `config.yaml`.
- Infrequent updates.

#### 🌈 [RemindMe](https://github.com/CubicrootXYZ/RemindMe) by **CubicrootXYZ**

Pros:
- Offers the most extensive feature set of any bot.
- Supports time zones.
- Includes an API.

Cons:
- It is essentially a task manager within a messenger - or an interface for a full-fledged task management app - rather than a simple reminder bot. Its functionality is overkill for most servers.
- Supports only English.

#### Other

- [reminder](https://github.com/maubot/reminder) for Maubot: supports time zones as well as multilingual command input (with an easy way to add your own language). However, it is designed for a plugin-based Matrix bot system that requires installation (though a [web version of the bot](https://t2bot.io/reminderbot/) is available). The last release was in 2022.
- [matrix_tomato_reminder_bot](https://gitverse.ru/progserega/matrix_tomato_reminder_bot) by **progserega**: a bilingual bot based on `matrix-nio` with basic functionality.
- [YARB](https://github.com/dfuchss/YARB) by **dfuchss**: supports advance notifications and features a particularly interesting function for creating reminder polls with a voting deadline; these polls send the winning result to participants once the set time arrives. However, it does not support encrypted rooms or time zones. It is monolingual.
- Bots based on an obsolescent framework [matrix-bot-sdk](https://github.com/turt2live/matrix-bot-sdk).

## Beyond the Quick Start
| ⚙️                                                                                                                                                          | 💬                                                                                                             | ☑️                                                                                                                                                                                                         |
| ----------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| For a full description of bot settings, see the [ configuration.md](https://github.com/outarde/remindrix/blob/main/docs/configuration.md) help page. | For details on using the bot, see [usage.md](https://github.com/outarde/remindrix/blob/main/docs/usage.md). | For information on interacting with the Matrix homeserver and managing your account, including **device verification**, see [matrix.md](https://github.com/outarde/remindrix/blob/main/docs/matrix.md). |

---
I am developing this bot with a focus on users, to make communication via the Matrix protocol more convenient where it is an indispensable option for personal, non-censored communication. 

You can read more about the original goals of this project in this [Reddit post](https://www.reddit.com/r/matrixdotorg/comments/1vfs5s9/new_matrix_reminder_bot/). Your suggestions and issue reports are invaluable for me and the 🤖!
