//! The skills in `skills/`, which `scripts/osom-server-zeroclaw.sh` installs
//! into ZeroClaw for the space agents.

use std::path::Path;

/// ZeroClaw's skill audit refuses a skill with a Markdown link to a path
/// outside the skill, even one inside backticks. That skill never installs,
/// and the agents keep reading an older copy. Links to the web pass, so a
/// skill shows a space path as plain code instead.
#[test]
fn every_skill_links_only_to_the_web() {
    let skills = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills");
    let mut refused = Vec::new();
    for entry in std::fs::read_dir(&skills).expect("the skills folder") {
        let file = entry.expect("a skill").path().join("SKILL.md");
        let Ok(text) = std::fs::read_to_string(&file) else { continue };
        for target in link_targets(&text) {
            let web = ["http://", "https://", "mailto:", "#"].iter().any(|p| target.starts_with(p));
            if !web {
                refused.push(format!("{}: ({target})", file.display()));
            }
        }
    }
    assert!(refused.is_empty(), "ZeroClaw would refuse these links: {refused:#?}");
}

/// The target of every `[text](target)`, wherever it is, as ZeroClaw's audit
/// finds them.
fn link_targets(markdown: &str) -> impl Iterator<Item = &str> {
    markdown
        .split("](")
        .skip(1)
        .filter_map(|rest| rest.split_once(')').map(|(target, _)| target.trim()))
}
