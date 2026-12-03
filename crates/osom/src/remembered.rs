//! What the window remembers of answers only the gateway gives, such as the
//! names of a space's Telegram groups and its bots' usernames: by space, so
//! that nothing one space learnt shows in another, and for a few minutes, so
//! that a view opens with them and asks again only for what is missing or
//! old.
use crate::live::Live;
use std::collections::HashMap;

/// How long an answer counts as fresh, in milliseconds.
pub(super) const FRESH_MS: u64 = 5 * 60 * 1000;

/// A space on a gateway, as the window files everything it keeps of one
/// (`live::space_key`, whatever the case of its id).
pub(super) type SpaceKey = String;

/// The space `live` shows; none, `""`, without a gateway.
pub(super) fn space_key(live: Option<&Live>) -> SpaceKey {
    live.map(|l| crate::live::space_key(&l.endpoints)).unwrap_or_default()
}

/// Answers by space, then by key, each with when it came (ms).
#[derive(Debug)]
pub(super) struct Remembered<T> {
    spaces: HashMap<SpaceKey, HashMap<String, (u64, T)>>,
}

impl<T> Default for Remembered<T> {
    fn default() -> Self {
        Self { spaces: HashMap::new() }
    }
}

impl<T: Clone> Remembered<T> {
    /// What `space` learnt about `key`, however old.
    pub fn get(&self, space: &SpaceKey, key: &str) -> Option<&T> {
        self.spaces.get(space)?.get(key).map(|(_, value)| value)
    }

    /// Everything `space` learnt, by key, however old.
    pub fn of(&self, space: &SpaceKey) -> HashMap<String, T> {
        let known = self.spaces.get(space).into_iter().flatten();
        known.map(|(key, (_, value))| (key.clone(), value.clone())).collect()
    }

    /// Of `keys`, those `space` hasn't learnt, or learnt more than
    /// [`FRESH_MS`] before `now`: the ones to ask about.
    pub fn stale(&self, space: &SpaceKey, keys: impl IntoIterator<Item = String>, now: u64) -> Vec<String> {
        let known = self.spaces.get(space);
        keys.into_iter()
            .filter(|key| known.and_then(|k| k.get(key)).is_none_or(|(at, _)| now.saturating_sub(*at) > FRESH_MS))
            .collect()
    }

    /// Keep what `space` learnt about `key` at `now`.
    pub fn keep(&mut self, space: &SpaceKey, key: String, value: T, now: u64) {
        self.spaces.entry(space.clone()).or_default().insert(key, (now, value));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_space_remembers_its_own_answers_for_a_few_minutes() {
        let (family, work) = ("gw\nfamily".to_string(), "gw\nwork".to_string());
        let mut names = Remembered::default();
        names.keep(&family, "-1001".into(), "Car family", 1_000);
        assert_eq!(names.get(&family, "-1001"), Some(&"Car family"));
        assert_eq!(names.get(&work, "-1001"), None, "another space learnt nothing");
        assert!(names.of(&work).is_empty());
        let ask = |names: &Remembered<&str>, space, now| names.stale(space, ["-1001".to_string(), "-1002".to_string()], now);
        assert_eq!(ask(&names, &family, 1_000 + FRESH_MS), ["-1002"], "only what it lacks while fresh");
        assert_eq!(ask(&names, &family, 1_001 + FRESH_MS), ["-1001", "-1002"], "and what grew old");
        assert_eq!(ask(&names, &work, 1_000), ["-1001", "-1002"]);
        assert_eq!(names.get(&family, "-1001"), Some(&"Car family"), "an old answer is shown until a new one comes");
    }

    #[test]
    fn a_space_is_one_whatever_the_case_of_its_id() {
        use osom_hub::{Endpoints, ZeroClaw};
        use std::sync::Arc;
        let live = |id: &str| Live::of(Endpoints::new(id, "http://127.0.0.1:1", "family"), None, Arc::new(ZeroClaw::new("http://127.0.0.1:1", None)));
        // The Mac's copy may keep "Family" where the server says "family".
        assert_eq!(space_key(Some(&live("Family"))), space_key(Some(&live("family"))));
        assert_ne!(space_key(Some(&live("family"))), space_key(Some(&live("work"))));
    }
}
