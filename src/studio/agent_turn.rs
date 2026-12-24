//! What keeps a turn of the panel's agent from going on and on.
//!
//! Mostly that's a problem it can't solve: it changes something, checks,
//! finds the problem still there (or the one its last fix had taken away),
//! and tries again. So each problem is followed through the turn, and one
//! that outlasts a couple of rounds of changes is called off. Behind that
//! there's the clock: it's asked to finish, then told to, then stopped.
//!
//! What it's told goes with the result of its next tool call, the one way
//! to reach any of the agents while it works.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

const MIN: u64 = 60;
/// When it's asked to start finishing.
const SOON: Duration = Duration::from_secs(5 * MIN);
/// When it's told to finish what it's on, and sum up.
const WRAP: Duration = Duration::from_secs(10 * MIN);
/// How long it has for that before it's stopped.
const GRACE: Duration = Duration::from_secs(5 * MIN);
/// What Keep Going gives it, from when it's pressed.
const MORE: Duration = Duration::from_secs(10 * MIN);

/// The rounds of changes a problem may outlast before the agent's told to
/// leave it, if it has tried; and before it's told to, tried or not.
const TRIES: u32 = 2;
const TOO_MANY: u32 = 4;
/// The reviews in one turn (each after changes) the last of which says to
/// finish.
const REVIEWS: u32 = 3;
/// The most problems named in one note.
const NAMED: usize = 8;

/// A problem the checks found: its object's name, and what it is (without
/// its measurements).
pub type Problem = (Option<String>, String);

/// What the checks found when a tool call looked: in which document (its
/// recovery number), and whether the call was a whole review.
pub struct Checked {
    pub rec: u32,
    pub problems: Vec<Problem>,
    pub review: bool,
    /// What was looked at is a version being made to choose between
    /// (`start_variants`): each starts from the original again, so what's
    /// wrong with the original hasn't been tried at and outlasted.
    pub version: bool,
}

/// One turn's clock, and what's been tried in it.
#[derive(Default)]
pub struct Turn {
    /// When it's to wrap up (from when the prompt was sent), once Keep
    /// Going has put that off.
    wrap: Option<Duration>,
    /// It's been asked to start finishing.
    told_soon: bool,
    /// Keep Going was pressed, and it hasn't been told.
    more: bool,
    /// It has changed something since it last checked, and since it last
    /// had a review.
    edited: bool,
    edited_since_review: bool,
    reviews: u32,
    /// Each problem seen this turn, and how many rounds of changes it has
    /// been there after. (One that goes and comes back keeps its count:
    /// that's going round in circles.)
    seen: HashMap<(u32, Problem), u32>,
}

impl Turn {
    fn wrap(&self) -> Duration {
        self.wrap.unwrap_or(WRAP)
    }

    /// It's time to wrap up.
    pub fn wrapping(&self, elapsed: Duration) -> bool {
        elapsed >= self.wrap()
    }

    /// How long till it's stopped.
    pub fn left(&self, elapsed: Duration) -> Duration {
        (self.wrap() + GRACE).saturating_sub(elapsed)
    }

    /// Keep Going: more time, from now.
    pub fn keep_going(&mut self, elapsed: Duration) {
        self.wrap = Some(elapsed + MORE);
        self.more = true;
    }

    /// What there is to tell it of the time, if anything. (Once each,
    /// except to wrap up: that's said with every result till it does.)
    pub fn time_note(&mut self, elapsed: Duration) -> Option<String> {
        let mins = |d: Duration| d.as_secs().div_ceil(MIN).max(1);
        if self.wrapping(elapsed) {
            self.more = false;
            self.told_soon = true;
            return Some(format!(
                "Time to wrap up: finish the change you're on (or undo it, if it isn't an improvement), start nothing new, and end your turn with a short summary that says what's left. ZigZag ends the turn itself in about {} min.",
                mins(self.left(elapsed))
            ));
        }
        if std::mem::take(&mut self.more) {
            self.told_soon = true;
            return Some(format!(
                "The person asked you to keep going: you needn't wrap up yet. You have about {} more min.",
                mins(self.wrap() - elapsed)
            ));
        }
        if elapsed >= SOON && !std::mem::replace(&mut self.told_soon, true) {
            return Some(format!(
                "You've been working for {} min. Start finishing: do what matters most of what's left, leave what doesn't, and don't go back over what's already good. You have about {} more min.",
                elapsed.as_secs() / MIN,
                mins(self.wrap() - elapsed)
            ));
        }
        None
    }

    /// It changed something (an undo is a change too: it tried, and went
    /// back).
    pub fn changed(&mut self) {
        self.edited = true;
        self.edited_since_review = true;
    }

    /// It looked at what's wrong: what there is to tell it of what it
    /// hasn't been able to fix, if anything.
    pub fn checked(&mut self, c: Checked) -> Option<String> {
        // (Looked at again with nothing changed: nothing was tried.)
        let round = std::mem::take(&mut self.edited) && !c.version;
        let now: HashSet<Problem> = c.problems.into_iter().collect();
        let mut stuck: Vec<(u32, Problem)> = Vec::new();
        for p in now {
            let tries = match self.seen.entry((c.rec, p.clone())) {
                std::collections::hash_map::Entry::Vacant(e) => *e.insert(0),
                std::collections::hash_map::Entry::Occupied(mut e) => {
                    *e.get_mut() += u32::from(round);
                    *e.get()
                }
            };
            if tries >= TRIES {
                stuck.push((tries, p));
            }
        }
        let mut notes = Vec::new();
        if !stuck.is_empty() {
            stuck.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            let list = |v: &[&Problem]| {
                let mut named: Vec<String> = v
                    .iter()
                    .take(NAMED)
                    .map(|(object, what)| {
                        format!("{}: {what}", object.as_deref().unwrap_or("the design"))
                    })
                    .collect();
                if v.len() > NAMED {
                    named.push(format!("and {} more", v.len() - NAMED));
                }
                named.join("; ")
            };
            let (firm, soft): (Vec<_>, Vec<_>) = stuck.iter().partition(|s| s.0 >= TOO_MANY);
            let of = |v: Vec<&(u32, Problem)>| list(&v.iter().map(|s| &s.1).collect::<Vec<_>>());
            if !firm.is_empty() {
                notes.push(format!(
                    "Stop working on these; they're still here after {TOO_MANY} or more rounds of changes: {}. Undo what didn't help, leave them as they are, and say so in your summary.",
                    of(firm)
                ));
            }
            if !soft.is_empty() {
                notes.push(format!(
                    "Still here (or back again) after {TRIES} or more rounds of changes: {}. If you've already tried to fix one of these, don't try again: undo what didn't help, leave it, and say in your summary that it's left and why. A problem you can't fix is fine to leave.",
                    of(soft)
                ));
            }
        }
        if c.review && (self.reviews == 0 || std::mem::take(&mut self.edited_since_review)) {
            self.edited_since_review = false;
            self.reviews += 1;
        }
        if c.review && self.reviews >= REVIEWS {
            notes.push(format!(
                "That's {} reviews this turn, with changes between them. If you're fixing what they find, finish now: keep what's better, start no more rounds, and say in your summary what's left.",
                self.reviews
            ));
        }
        (!notes.is_empty()).then(|| notes.join("\n"))
    }
}

/// Whether a call to `tool` looks at all that's wrong with the design, and
/// whether as a whole review. (A batch does what its steps do.)
pub fn checks(tool: &str, args: &serde_json::Value) -> Option<bool> {
    match tool {
        "review_design" => Some(true),
        "check_design" => Some(false),
        "batch" => steps(args).filter_map(|(t, a)| checks(t, a)).max(),
        _ => None,
    }
}

/// Whether a call to `tool` may change the design.
pub fn changes(tool: &str, args: &serde_json::Value) -> bool {
    match tool {
        "batch" => steps(args).any(|(t, a)| changes(t, a)),
        // (These aren't read-only to the undo history, but they change
        // nothing that's sewn.)
        "review_design" | "select" | "offer_choices" | "ask_teach_or_do" | "show_comparison" | "save_variant"
        | "start_variants" | "resolve_note" | "switch_document" | "save" | "export" | "export_names" | "export_sizes"
        | "send_to_machine" | "send_to_skitch" | "make_picture" => false,
        _ => !crate::tools::is_read_only_tool(tool),
    }
}

fn steps(args: &serde_json::Value) -> impl Iterator<Item = (&str, &serde_json::Value)> {
    args["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| Some((s["tool"].as_str()?, &s["arguments"])))
        // (A batch in a batch isn't run.)
        .filter(|(t, _)| *t != "batch")
}

/// A length of time as a clock shows it: 5:43.
pub fn clock(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn look(t: &mut Turn, of: &[&str], review: bool) -> Option<String> {
        t.checked(Checked {
            rec: 1,
            problems: of.iter().map(|p| (Some("leaf".into()), p.to_string())).collect(),
            review,
            version: false,
        })
    }

    #[test]
    fn a_problem_that_outlasts_its_fixes_is_called_off() {
        let mut t = Turn::default();
        t.changed();
        assert_eq!(look(&mut t, &["holes", "thick"], false), None, "found");
        // Looked at again, with nothing tried.
        for _ in 0..5 {
            assert_eq!(look(&mut t, &["holes", "thick"], false), None);
        }
        t.changed();
        assert_eq!(look(&mut t, &["holes", "thick"], false), None, "tried once");
        t.changed();
        // One fixed, one not.
        let said = look(&mut t, &["holes"], false).expect("tried twice");
        assert!(said.contains("leaf: holes") && !said.contains("thick"), "{said}");
        assert!(said.contains("If you've already tried"), "{said}");
        t.changed();
        look(&mut t, &["holes"], false);
        t.changed();
        let said = look(&mut t, &["holes", "new"], false).unwrap();
        assert!(said.contains("Stop working on these"), "{said}");
        assert!(!said.contains("new"), "{said}");
        // Another document's isn't the same problem.
        t.changed();
        let other = Checked {
            rec: 2,
            problems: vec![(Some("leaf".into()), "holes".into())],
            review: false,
            version: false,
        };
        assert_eq!(t.checked(other), None);
    }

    /// Versions made to choose between each start from the original: what's
    /// wrong with it hasn't outlasted anything by the time the last is made.
    #[test]
    fn making_versions_isnt_going_round_in_circles() {
        let mut t = Turn::default();
        for _ in 0..6 {
            t.changed();
            let version = Checked {
                rec: 1,
                problems: vec![(Some("leaf".into()), "holes".into())],
                review: false,
                version: true,
            };
            assert_eq!(t.checked(version), None);
        }
        // (And what's tried at afterwards starts from nothing.)
        t.changed();
        assert_eq!(look(&mut t, &["holes"], false), None);
        let none = serde_json::json!({});
        for tool in ["start_variants", "save_variant", "send_to_machine", "send_to_skitch"] {
            assert!(!changes(tool, &none), "{tool}");
        }
    }

    #[test]
    fn fixes_that_undo_each_other_are_called_off_too() {
        let mut t = Turn::default();
        let mut said = None;
        for k in 0..8 {
            t.changed();
            said = look(&mut t, &[if k % 2 == 0 { "holes" } else { "gap" }], false);
            if said.is_some() {
                assert_eq!(k, 4, "each back for the second time");
                break;
            }
        }
        assert!(said.expect("going round in circles").contains("back again"));
    }

    #[test]
    fn reviews_with_changes_between_them_come_to_an_end() {
        // (A new problem each time: there's no one of them to call off.)
        let mut t = Turn::default();
        assert_eq!(look(&mut t, &["a"], true), None);
        assert_eq!(look(&mut t, &["a"], true), None, "nothing changed");
        t.changed();
        // (A check between doesn't use up the change.)
        assert_eq!(look(&mut t, &["b"], false), None);
        assert_eq!(look(&mut t, &["b"], true), None);
        assert_eq!(look(&mut t, &["b"], true), None, "still the second");
        t.changed();
        let said = look(&mut t, &["c"], true).unwrap();
        assert!(said.contains("3 reviews") && said.contains("finish now"), "{said}");
    }

    #[test]
    fn it_is_asked_to_finish_then_told_to_then_out_of_time() {
        let at = |m: u64| Duration::from_secs(m * MIN);
        let mut t = Turn::default();
        assert_eq!(t.time_note(at(4)), None);
        let said = t.time_note(at(5)).unwrap();
        assert!(said.contains("working for 5 min") && said.contains("5 more min"), "{said}");
        assert_eq!(t.time_note(at(6)), None, "once");
        assert!(!t.wrapping(at(9)) && t.wrapping(at(10)));
        for m in [10, 12] {
            let said = t.time_note(at(m)).unwrap();
            assert!(said.contains("Time to wrap up"), "every time: {said}");
        }
        assert_eq!(t.left(at(12)), at(3));
        assert_eq!(t.left(at(15)), Duration::ZERO);
        // Keep Going: ten minutes from then, and it's told.
        t.keep_going(at(12));
        assert!(!t.wrapping(at(21)));
        assert!(t.time_note(at(13)).unwrap().contains("9 more min"));
        assert_eq!(t.time_note(at(14)), None);
        assert!(t.time_note(at(22)).unwrap().contains("Time to wrap up"));
        assert_eq!(t.left(at(22)), at(5));
        assert_eq!(t.left(at(27)), Duration::ZERO);
    }

    #[test]
    fn a_batch_does_what_its_steps_do() {
        let batch = |tools: &[&str]| {
            json!({ "steps": tools.iter().map(|t| json!({ "tool": t })).collect::<Vec<_>>() })
        };
        let none = json!({});
        assert_eq!(checks("check_design", &none), Some(false));
        assert_eq!(checks("batch", &batch(&["set_object", "check_design"])), Some(false));
        assert_eq!(checks("batch", &batch(&["check_design", "review_design"])), Some(true));
        assert_eq!(checks("batch", &batch(&["set_object"])), None);
        assert!(changes("undo", &none) && changes("set_object", &none));
        assert!(changes("batch", &batch(&["check_design", "set_object"])));
        assert!(!changes("batch", &batch(&["check_design", "get_path"])));
        assert!(!changes("review_design", &none) && !changes("render_preview", &none));
    }

    #[test]
    fn the_time_is_shown_as_a_clock_shows_it() {
        for (s, shown) in [(7, "0:07"), (343, "5:43"), (3600, "1:00:00")] {
            assert_eq!(clock(Duration::from_secs(s)), shown);
        }
    }
}
