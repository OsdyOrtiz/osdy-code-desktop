//! Work an agent keeps running besides its own turn (subagents and
//! background jobs), and the light the window shows for agents, tabs,
//! workspaces and workspace groups.

use std::ops::AddAssign;

use crate::i18n::{Language, tr};

/// What runs in the background of an agent, a tab or a workspace.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Background {
    pub subagents: usize,
    pub jobs: usize,
}

impl Background {
    /// Only what runs now: subagents whose status is `running` and jobs
    /// still running. Queued or waiting subagents don't count.
    pub fn count<'a>(
        subagent_statuses: impl IntoIterator<Item = &'a str>,
        jobs_running: impl IntoIterator<Item = bool>,
    ) -> Self {
        Self {
            subagents: subagent_statuses
                .into_iter()
                .filter(|status| *status == "running")
                .count(),
            jobs: jobs_running.into_iter().filter(|running| *running).count(),
        }
    }

    pub fn is_idle(self) -> bool {
        self.subagents == 0 && self.jobs == 0
    }

    /// "1 subagent and 2 jobs in background"; `None` when nothing runs.
    pub fn describe(self) -> Option<String> {
        self.describe_in(Language::English)
    }

    pub fn describe_in(self, language: Language) -> Option<String> {
        let parts: Vec<String> = [
            (self.subagents, "{count} subagent", "{count} subagents"),
            (self.jobs, "{count} job", "{count} jobs"),
        ]
        .into_iter()
        .filter(|(count, _, _)| *count > 0)
        .map(|(count, one, many)| plural(language, count, one, many))
        .collect();
        (!parts.is_empty()).then(|| {
            tr(language, "{activity} in background")
                .replace("{activity}", &parts.join(tr(language, " and ")))
        })
    }
}

impl AddAssign for Background {
    fn add_assign(&mut self, other: Self) {
        self.subagents += other.subagents;
        self.jobs += other.jobs;
    }
}

/// The one activity light: variants are ordered from most to least urgent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Light {
    NeedsYou,
    Working,
    Subagents,
    Jobs,
}

/// The visual that represents a light on a vertical tab or split pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavigatorIndicator {
    Dot,
    Outline,
    Orbit,
    Spinner,
    StillLoader,
}

impl Light {
    /// The most urgent light across a workspace group's members.
    pub fn most_urgent(lights: impl IntoIterator<Item = Option<Self>>) -> Option<Self> {
        lights.into_iter().flatten().min()
    }

    pub fn navigator_indicator(self, compact: bool, reduce_motion: bool) -> NavigatorIndicator {
        use NavigatorIndicator::*;
        match (self, compact, reduce_motion) {
            (Self::NeedsYou, true, _) | (Self::Working, true, true) => Outline,
            (Self::Working, true, false) => Orbit,
            (Self::Working, false, false) => Spinner,
            (Self::Working, false, true) => StillLoader,
            _ => Dot,
        }
    }

    pub fn of(needs_you: bool, working: bool, background: Background) -> Option<Self> {
        if needs_you {
            Some(Self::NeedsYou)
        } else if working {
            Some(Self::Working)
        } else if background.subagents > 0 {
            Some(Self::Subagents)
        } else if background.jobs > 0 {
            Some(Self::Jobs)
        } else {
            None
        }
    }

    /// Whether the light breathes: everything that runs, not a wait on you.
    pub fn pulses(self) -> bool {
        self != Self::NeedsYou
    }

    /// What the light says about a single agent or tab.
    pub fn what(self) -> &'static str {
        self.what_in(Language::English)
    }

    fn what_key(self) -> &'static str {
        match self {
            Self::NeedsYou => "An agent here needs you",
            Self::Working => "Agents are working here",
            Self::Subagents => "Subagents are running in background",
            Self::Jobs => "Jobs are running in background",
        }
    }

    pub fn what_in(self, language: Language) -> &'static str {
        tr(language, self.what_key())
    }

    /// The switcher's badge for `count` agents, subagents or jobs.
    pub fn badge(self, count: usize) -> String {
        self.badge_in(Language::English, count)
    }

    pub fn badge_in(self, language: Language, count: usize) -> String {
        match (self, count) {
            (Self::NeedsYou, 1) => tr(language, "needs you").to_string(),
            (Self::NeedsYou, n) => {
                tr(language, "{count} need you").replace("{count}", &n.to_string())
            }
            (Self::Working, 1) => tr(language, "working").to_string(),
            (Self::Working, n) => {
                tr(language, "{count} working").replace("{count}", &n.to_string())
            }
            (Self::Subagents, n) => plural(language, n, "{count} subagent", "{count} subagents"),
            (Self::Jobs, n) => plural(language, n, "{count} job", "{count} jobs"),
        }
    }
}

fn plural(language: Language, count: usize, one: &'static str, many: &'static str) -> String {
    let template = if count == 1 { one } else { many };
    tr(language, template).replace("{count}", &count.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_only_running_subagents_and_jobs() {
        let background = Background::count(
            ["running", "queued", "waiting", "completed", "running"],
            [true, false, true, true],
        );
        assert_eq!(
            background,
            Background {
                subagents: 2,
                jobs: 3
            }
        );
        assert!(!background.is_idle());
        assert!(Background::count([], []).is_idle());
    }

    #[test]
    fn adds_up_across_agents() {
        let mut total = Background::default();
        total += Background {
            subagents: 1,
            jobs: 0,
        };
        total += Background {
            subagents: 2,
            jobs: 3,
        };
        assert_eq!(
            total,
            Background {
                subagents: 3,
                jobs: 3
            }
        );
    }

    #[test]
    fn describes_what_runs_in_background() {
        let describe = |subagents, jobs| Background { subagents, jobs }.describe();
        assert_eq!(describe(0, 0), None);
        assert_eq!(describe(1, 0).as_deref(), Some("1 subagent in background"));
        assert_eq!(describe(0, 2).as_deref(), Some("2 jobs in background"));
        assert_eq!(
            describe(2, 1).as_deref(),
            Some("2 subagents and 1 job in background")
        );
    }

    #[test]
    fn the_most_urgent_activity_lights_up() {
        let both = Background {
            subagents: 1,
            jobs: 1,
        };
        let jobs = Background {
            subagents: 0,
            jobs: 1,
        };
        assert_eq!(Light::of(true, true, both), Some(Light::NeedsYou));
        assert_eq!(Light::of(false, true, both), Some(Light::Working));
        assert_eq!(Light::of(false, false, both), Some(Light::Subagents));
        assert_eq!(Light::of(false, false, jobs), Some(Light::Jobs));
        assert_eq!(Light::of(false, false, Background::default()), None);
    }

    #[test]
    fn workspace_group_light_is_absent_when_idle() {
        assert_eq!(Light::most_urgent([None, None]), None);
        assert_eq!(Light::most_urgent([]), None);
    }

    #[test]
    fn workspace_group_light_shows_running_work() {
        assert_eq!(
            Light::most_urgent([None, Some(Light::Working)]),
            Some(Light::Working)
        );
        assert_eq!(
            Light::most_urgent([Some(Light::Jobs), Some(Light::Working)]),
            Some(Light::Working)
        );
    }

    #[test]
    fn workspace_group_light_prefers_attention_to_running_work() {
        for lights in [
            [Some(Light::Working), Some(Light::NeedsYou)],
            [Some(Light::NeedsYou), Some(Light::Working)],
        ] {
            assert_eq!(Light::most_urgent(lights), Some(Light::NeedsYou));
        }
    }

    #[test]
    fn workspace_group_light_shows_background_work() {
        assert_eq!(
            Light::most_urgent([None, Some(Light::Jobs)]),
            Some(Light::Jobs)
        );
        assert_eq!(
            Light::most_urgent([Some(Light::Jobs), Some(Light::Subagents)]),
            Some(Light::Subagents)
        );
    }

    #[test]
    fn compact_tabs_outline_attention_before_animating_work() {
        use NavigatorIndicator::*;
        for reduced in [false, true] {
            assert_eq!(Light::NeedsYou.navigator_indicator(true, reduced), Outline);
        }
        assert_eq!(Light::Working.navigator_indicator(true, false), Orbit);
        assert_eq!(Light::Working.navigator_indicator(true, true), Outline);
    }

    #[test]
    fn expanded_tabs_spin_only_for_work() {
        use NavigatorIndicator::*;
        for reduced in [false, true] {
            assert_eq!(Light::NeedsYou.navigator_indicator(false, reduced), Dot);
        }
        assert_eq!(Light::Working.navigator_indicator(false, false), Spinner);
        assert_eq!(Light::Working.navigator_indicator(false, true), StillLoader);
    }

    #[test]
    fn navigator_keeps_background_lights_as_dots() {
        for compact in [false, true] {
            for reduced in [false, true] {
                for light in [Light::Subagents, Light::Jobs] {
                    assert_eq!(
                        light.navigator_indicator(compact, reduced),
                        NavigatorIndicator::Dot
                    );
                }
            }
        }
    }

    #[test]
    fn only_a_wait_on_you_stays_still() {
        assert!(!Light::NeedsYou.pulses());
        assert!(Light::Working.pulses());
        assert!(Light::Subagents.pulses());
        assert!(Light::Jobs.pulses());
    }

    #[test]
    fn badges_count_what_lights_up() {
        assert_eq!(Light::NeedsYou.badge(1), "needs you");
        assert_eq!(Light::NeedsYou.badge(2), "2 need you");
        assert_eq!(Light::Working.badge(1), "working");
        assert_eq!(Light::Working.badge(3), "3 working");
        assert_eq!(Light::Subagents.badge(1), "1 subagent");
        assert_eq!(Light::Jobs.badge(2), "2 jobs");
    }
}
