//! Topics in a SilverBullet space that a ZeroClaw agent maintains.
//!
//! The space is the source of truth. A top-level folder is a topic (`car/`,
//! `wedding/`) and its sub-folders are sub-topics. Pages in `people/`, and any
//! page a channel routes to directly, are topics of their own
//! (`people/nikki-sample`). The space README maps Slack and Telegram chats to
//! folders, `reminders.md` holds every deadline, and `<folder>/questions.md`
//! holds open questions. This crate only parses; `osom-hub` does the I/O.
//!
//! `space` has the topics, `routes` the channels that feed them, `planning`
//! reminders, key dates and questions, `delivery` the chat each reminder is
//! sent to, `chats` the agent's conversations,
//! `page` what is read from a page, `telegram` a topic's own Telegram group
//! and the chats the bot is in, `notes` a topic's notes, `calendar` how a
//! date is written, and `activity` what the agent does: its scheduled jobs,
//! their runs and the steps of its turns.
mod activity;
pub mod calendar;
mod chats;
mod delivery;
mod notes;
mod page;
mod planning;
mod routes;
mod space;
mod telegram;
#[cfg(test)]
mod tests;

pub use activity::*;
pub use chats::*;
pub use delivery::*;
pub use notes::*;
pub use page::*;
pub use planning::*;
pub use routes::*;
pub use space::*;
pub use telegram::*;
