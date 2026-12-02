//! Messages for a space's agent that have not reached it: written while the
//! gateway or the agent could not be reached, sent once they answer. On a
//! Mac or an iPhone they are kept in a file beside the copies of the
//! gateway's spaces, so they outlive the app; in a browser, with the page.
use crate::{Endpoints, Result};
use serde::{Deserialize, Serialize};

/// A message waiting for the agent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Waiting {
    /// Tells one waiting message from another.
    pub id: String,
    /// The conversation it belongs to.
    pub session: String,
    /// What the conversation is called in the agent's dashboard (`Ask::name`).
    pub name: String,
    pub content: String,
    /// Sent ahead of `content` when the conversation is new (`Ask::preamble`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preamble: Option<String>,
    /// When it was written, in Unix seconds.
    pub at: i64,
}

/// A space's messages waiting for its agent, oldest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChatOutbox {
    /// Where they are kept; `None` keeps them in memory.
    path: Option<std::path::PathBuf>,
    waiting: Vec<Waiting>,
}

impl ChatOutbox {
    /// The outbox of `endpoints`'s space, as last kept.
    pub fn open(endpoints: &Endpoints) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            // A space's id is matched without regard to case, as on the server.
            let file = format!("{}.json", crate::encode(&endpoints.space.to_ascii_lowercase()));
            let path = endpoints.spaces_root().ok().map(|root| root.join("chat-outbox").join(file));
            Self::at(path)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = endpoints;
            Self::default()
        }
    }

    /// The outbox kept at `path`, as last kept there.
    pub fn at(path: Option<std::path::PathBuf>) -> Self {
        let waiting = path
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self { path, waiting }
    }

    /// The messages waiting, oldest first.
    pub fn waiting(&self) -> &[Waiting] {
        &self.waiting
    }

    /// Keep `message` until it is sent.
    pub fn add(&mut self, message: Waiting) -> Result<()> {
        self.waiting.push(message);
        self.save()
    }

    /// Forget message `id`: it was sent, or the user took it back.
    pub fn remove(&mut self, id: &str) -> Result<()> {
        self.waiting.retain(|w| w.id != id);
        self.save()
    }

    fn save(&self) -> Result<()> {
        let Some(path) = &self.path else { return Ok(()) };
        let write = || -> std::io::Result<()> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            // Whole or not at all: written aside, then put in its place.
            let aside = path.with_extension("json.new");
            std::fs::write(&aside, serde_json::to_vec_pretty(&self.waiting)?)?;
            std::fs::rename(&aside, path)
        };
        write().map_err(|e| format!("Could not keep the message to send later ({e})"))
    }
}

impl Waiting {
    /// `content` for conversation `session` (called `name`), written now.
    pub fn new(session: String, name: String, content: String, preamble: Option<String>) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let id = format!("w{}-{}", margin_core::dates::now_ms(), COUNT.fetch_add(1, Ordering::Relaxed));
        Self { id, session, name, content, preamble, at: margin_core::dates::now() }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    fn waiting(id: &str, content: &str) -> Waiting {
        Waiting { id: id.into(), session: "topic-car".into(), name: "Osom · Car".into(), content: content.into(), preamble: None, at: 1 }
    }

    #[test]
    fn waiting_messages_outlive_the_app_in_the_order_written() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chat-outbox").join("family.json");
        let mut outbox = ChatOutbox::at(Some(path.clone()));
        outbox.add(waiting("a", "When is the MOT?")).unwrap();
        outbox.add(waiting("b", "And the tyres?")).unwrap();
        outbox.remove("a").unwrap();
        outbox.add(waiting("c", "Thanks")).unwrap();

        let reopened = ChatOutbox::at(Some(path));
        let contents: Vec<&str> = reopened.waiting().iter().map(|w| w.content.as_str()).collect();
        assert_eq!(contents, ["And the tyres?", "Thanks"]);
        let new = || Waiting::new("general".into(), "Osom · General".into(), "Hi".into(), None);
        assert_ne!(new().id, new().id);
    }
}
