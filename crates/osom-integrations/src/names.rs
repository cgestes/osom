//! The names of a space and its agents on the gateway: what `osom-server`
//! accepts for a new space, the agents it gives one by default, and what a
//! new space may not share with another. The server enforces these rules
//! when it creates a space; the new-space wizard checks with the same
//! functions before it asks.

/// The name no space and no agent takes: ZeroClaw's own agent.
pub const RESERVED: &str = "default";

/// ZeroClaw's longest alias.
const ALIAS_MAX: usize = 63;

/// A space id, or the alias of an agent ZeroClaw has: 1 to 64 lowercase
/// letters, digits, `-` and `_`, starting with a letter or a digit. Safe as
/// a config key, a URL segment and a folder name.
pub fn is_valid_id(id: &str) -> bool {
    let b = id.as_bytes();
    (1..=64).contains(&b.len())
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter().all(|&c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-' || c == b'_')
}

/// ZeroClaw's rule for a new agent's alias (`validate_alias_key`): 1 to 63
/// lowercase letters, digits and single underscores, starting and ending
/// with a letter or a digit. No hyphens: `PATCH /api/config` refuses to
/// create them.
pub fn is_zeroclaw_alias(alias: &str) -> bool {
    let b = alias.as_bytes();
    (1..=ALIAS_MAX).contains(&b.len())
        && b[0].is_ascii_alphanumeric()
        && b[b.len() - 1].is_ascii_alphanumeric()
        && !alias.contains("__")
        && b.iter().all(|&c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}

/// The agent alias a name gives, which ZeroClaw accepts: `family-home` →
/// `family_home`, `My-Agent` → `my_agent`. A new space's agent by default
/// (from its id), and the alias to suggest for one ZeroClaw refuses.
pub fn agent_alias(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().map(|c| c.to_ascii_lowercase()) {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('_') {
            out.push('_');
        }
    }
    fit(out)
}

/// A new space's review agent by default: `scribe_` and its agent
/// (`family-home` → `scribe_family_home`).
pub fn review_alias(space_id: &str) -> String {
    fit(format!("scribe_{}", agent_alias(space_id)))
}

/// `alias` cut to ZeroClaw's 63 characters, with no `_` at its end.
fn fit(mut alias: String) -> String {
    alias.truncate(ALIAS_MAX);
    alias.trim_end_matches('_').to_string()
}

/// Why a name can't be a new space's id or one of its agents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameError {
    /// Not 1 to 64 lowercase letters, digits, `-` and `_` from a letter or
    /// a digit ([`is_valid_id`]).
    Invalid,
    /// [`RESERVED`].
    Reserved,
    /// An agent ZeroClaw doesn't have yet, whose alias it would refuse to
    /// create ([`is_zeroclaw_alias`]): suggest [`agent_alias`] of it.
    NotAnAlias,
}

/// Whether `id` can name a new space.
pub fn check_id(id: &str) -> Result<(), NameError> {
    if !is_valid_id(id) {
        Err(NameError::Invalid)
    } else if id == RESERVED {
        Err(NameError::Reserved)
    } else {
        Ok(())
    }
}

/// Whether `alias` can be an agent of a space, its agent or its review
/// agent. `new`: ZeroClaw doesn't have the agent yet and creates it, so it
/// must suit ZeroClaw's rule.
pub fn check_agent(alias: &str, new: bool) -> Result<(), NameError> {
    check_id(alias)?;
    if new && !is_zeroclaw_alias(alias) {
        return Err(NameError::NotAnAlias);
    }
    Ok(())
}

/// What a space on the gateway is called, and its agents (`""` for no
/// review agent).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpaceNames<'a> {
    pub id: &'a str,
    pub agent: &'a str,
    pub review_agent: &'a str,
}

/// The space among `spaces` (archived ones too) whose id is `id`. Ids
/// compare without case: a Mac's disk ignores it.
pub fn space_with_id<'a>(id: &str, spaces: impl IntoIterator<Item = SpaceNames<'a>>) -> Option<SpaceNames<'a>> {
    spaces.into_iter().find(|s| s.id.eq_ignore_ascii_case(id))
}

/// The space among `spaces` (archived ones too) that has agent `alias`, as
/// its agent or its review agent. A review agent reads one space only, so
/// it can't be one another space has.
pub fn space_with_agent<'a>(alias: &str, spaces: impl IntoIterator<Item = SpaceNames<'a>>) -> Option<SpaceNames<'a>> {
    spaces
        .into_iter()
        .find(|s| s.agent.eq_ignore_ascii_case(alias) || (!s.review_agent.is_empty() && s.review_agent.eq_ignore_ascii_case(alias)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_agents_follow_zeroclaws_alias_rule() {
        let long = "a".repeat(64);
        assert_eq!(agent_alias(&long).len(), 63, "cut to ZeroClaw's limit");
        assert!(is_zeroclaw_alias(&review_alias(&long)));
        assert_eq!(agent_alias("family-home"), "family_home");
        assert_eq!(agent_alias("climbing"), "climbing");
        assert_eq!(agent_alias("a--b_"), "a_b");
        assert_eq!(agent_alias("My__Agent"), "my_agent", "a suggestion for an alias ZeroClaw refuses");
        assert_eq!(review_alias("family-home"), "scribe_family_home");
        for ok in ["luc", "scribe_family_home", "a1", "x"] {
            assert!(is_zeroclaw_alias(ok), "{ok}");
        }
        for bad in ["scribe-family", "_x", "x_", "a__b", "Upper", "", &"a".repeat(64)] {
            assert!(!is_zeroclaw_alias(bad), "{bad}");
        }
    }

    #[test]
    fn a_new_agent_needs_zeroclaws_rule_and_a_known_one_only_the_ids() {
        assert_eq!(check_id("family-home"), Ok(()));
        assert_eq!(check_id("Family"), Err(NameError::Invalid));
        assert_eq!(check_id("-x"), Err(NameError::Invalid));
        assert_eq!(check_id(RESERVED), Err(NameError::Reserved));
        assert_eq!(check_agent("my-agent", true), Err(NameError::NotAnAlias));
        assert_eq!(check_agent("my-agent", false), Ok(()), "ZeroClaw has it already");
        assert_eq!(check_agent("default", false), Err(NameError::Reserved));
        assert_eq!(check_agent("my_agent", true), Ok(()));
    }

    #[test]
    fn a_name_another_space_has_is_found_without_case() {
        let spaces = [
            SpaceNames { id: "work", agent: "work", review_agent: "scribe_work" },
            SpaceNames { id: "home", agent: "luc", review_agent: "" },
        ];
        assert_eq!(space_with_id("WORK", spaces).map(|s| s.id), Some("work"));
        assert_eq!(space_with_id("family", spaces), None);
        assert_eq!(space_with_agent("scribe_work", spaces).map(|s| s.id), Some("work"), "a review agent");
        assert_eq!(space_with_agent("Luc", spaces).map(|s| s.id), Some("home"));
        assert_eq!(space_with_agent("", spaces), None, "no review agent is no name");
    }
}
