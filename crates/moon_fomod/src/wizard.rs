//! Walking an installer: which pages show, what each option is (required, unusable…), the
//! user's choices with each group's rule kept, and the files they add up to.

use std::collections::BTreeMap;

use crate::model::{Choice, ChoiceKind, ChoiceType, Condition, Config, FileEntry, FileState, GroupKind};

/// Flags set by chosen options: name → value.
pub type Flags = BTreeMap<String, String>;

/// The user's way through an installer.
#[derive(Debug, Clone)]
pub struct Wizard {
    config: Config,
    /// Plugins of the load order by lowercase name; absent means missing.
    plugins: BTreeMap<String, FileState>,
    /// Chosen or not, by step, group and option.
    chosen: Vec<Vec<Vec<bool>>>,
    /// Steps whose defaults were applied (on first showing: they may depend on flags).
    shown: Vec<bool>,
    page: usize,
}

impl Wizard {
    /// `plugins`: the load order's plugins and whether each is enabled.
    pub fn new(config: Config, plugins: impl IntoIterator<Item = (String, bool)>) -> Self {
        let plugins = plugins
            .into_iter()
            .map(|(name, on)| (name.to_lowercase(), if on { FileState::Active } else { FileState::Inactive }))
            .collect();
        let chosen =
            config.steps.iter().map(|s| s.groups.iter().map(|g| vec![false; g.choices.len()]).collect()).collect();
        let shown = vec![false; config.steps.len()];
        let mut wizard = Self { config, plugins, chosen, shown, page: 0 };
        wizard.page = wizard.next_visible(0).unwrap_or(wizard.config.steps.len());
        wizard.show(wizard.page);
        wizard
    }

    pub const fn config(&self) -> &Config {
        &self.config
    }

    /// The page shown; `None` for an installer without (visible) pages.
    pub fn page(&self) -> Option<usize> {
        (self.page < self.config.steps.len()).then_some(self.page)
    }

    /// Whether the installer's own requirements hold (else it should not run).
    pub fn requirements_met(&self) -> bool {
        self.config.requires.as_ref().is_none_or(|c| self.holds(c, &Flags::new()))
    }

    /// Whether a later page will show: "Next" rather than "Install".
    pub fn has_next(&self) -> bool {
        self.next_visible(self.page.saturating_add(1)).is_some()
    }

    pub fn has_back(&self) -> bool {
        self.config.steps[..self.page.min(self.config.steps.len())].iter().enumerate().any(|(i, _)| self.visible(i))
    }

    pub fn next(&mut self) {
        if let Some(next) = self.next_visible(self.page.saturating_add(1)) {
            self.page = next;
            self.show(next);
        }
    }

    pub fn back(&mut self) {
        if let Some(prev) = (0..self.page.min(self.config.steps.len())).rev().find(|&i| self.visible(i)) {
            self.page = prev;
        }
    }

    pub fn is_chosen(&self, step: usize, group: usize, choice: usize) -> bool {
        self.chosen[step][group][choice]
    }

    /// How an option is offered on its page.
    pub fn choice_type(&self, step: usize, group: usize, choice: usize) -> ChoiceType {
        let flags = self.flags_before(step);
        self.type_of(&self.config.steps[step].groups[group].choices[choice], &flags)
    }

    /// Click on an option, keeping the group's rule.
    pub fn toggle(&mut self, step: usize, group: usize, choice: usize) {
        let kind = self.config.steps[step].groups[group].kind;
        let ty = self.choice_type(step, group, choice);
        let on = self.chosen[step][group][choice];
        if ty == ChoiceType::NotUsable || kind == GroupKind::All || (on && ty == ChoiceType::Required) {
            return;
        }
        let row = &mut self.chosen[step][group];
        match kind {
            GroupKind::ExactlyOne => {
                row.iter_mut().enumerate().for_each(|(i, c)| *c = i == choice);
            }
            GroupKind::AtMostOne => {
                row.iter_mut().enumerate().for_each(|(i, c)| *c = i == choice && !on);
            }
            GroupKind::AtLeastOne => {
                // The last chosen one stays: the group needs one.
                if !on || row.iter().filter(|c| **c).count() > 1 {
                    row[choice] = !on;
                }
            }
            GroupKind::Any | GroupKind::All => row[choice] = !on,
        }
    }

    /// Whether every group of the page has an allowed number of choices.
    pub fn page_complete(&self) -> bool {
        let Some(step) = self.page() else { return true };
        self.config.steps[step].groups.iter().enumerate().all(|(g, group)| {
            let count = self.chosen[step][g].iter().filter(|c| **c).count();
            match group.kind {
                GroupKind::ExactlyOne => count == 1 || !self.any_usable(step, g),
                GroupKind::AtLeastOne => count >= 1 || !self.any_usable(step, g),
                GroupKind::AtMostOne => count <= 1,
                GroupKind::All | GroupKind::Any => true,
            }
        })
    }

    /// The files to install, lowest priority first (a later entry overwrites an earlier one
    /// going to the same place).
    pub fn plan(&self) -> Vec<FileEntry> {
        let flags = self.flags_before(self.config.steps.len());
        let mut files = self.config.required_files.clone();
        for (s, step) in self.config.steps.iter().enumerate().filter(|(s, _)| self.visible(*s)) {
            for (g, group) in step.groups.iter().enumerate() {
                for (c, choice) in group.choices.iter().enumerate() {
                    if self.chosen[s][g][c] {
                        files.extend(choice.files.iter().cloned());
                    }
                }
            }
        }
        for (cond, extra) in &self.config.conditional {
            if self.holds(cond, &flags) {
                files.extend(extra.iter().cloned());
            }
        }
        files.sort_by_key(|f| f.priority);
        files
    }

    /// Apply a page's defaults the first time it shows.
    fn show(&mut self, step: usize) {
        if step >= self.config.steps.len() || std::mem::replace(&mut self.shown[step], true) {
            return;
        }
        let flags = self.flags_before(step);
        for (g, group) in self.config.steps[step].groups.iter().enumerate() {
            let types: Vec<ChoiceType> = group.choices.iter().map(|c| self.type_of(c, &flags)).collect();
            let row = &mut self.chosen[step][g];
            for (c, ty) in types.iter().enumerate() {
                row[c] = match group.kind {
                    GroupKind::All => *ty != ChoiceType::NotUsable,
                    _ => matches!(ty, ChoiceType::Required | ChoiceType::Recommended),
                };
            }
            let single = matches!(group.kind, GroupKind::ExactlyOne | GroupKind::AtMostOne);
            if single && let Some(first) = row.iter().position(|c| *c) {
                row.iter_mut().enumerate().for_each(|(i, c)| *c = i == first);
            }
            let needs_one = matches!(group.kind, GroupKind::ExactlyOne | GroupKind::AtLeastOne);
            if needs_one
                && !row.contains(&true)
                && let Some(first) = types.iter().position(|t| *t != ChoiceType::NotUsable)
            {
                row[first] = true;
            }
        }
    }

    fn any_usable(&self, step: usize, group: usize) -> bool {
        (0..self.chosen[step][group].len()).any(|c| self.choice_type(step, group, c) != ChoiceType::NotUsable)
    }

    fn next_visible(&self, from: usize) -> Option<usize> {
        (from..self.config.steps.len()).find(|&i| self.visible(i))
    }

    fn visible(&self, step: usize) -> bool {
        self.config.steps[step].visible.as_ref().is_none_or(|c| self.holds(c, &self.flags_before(step)))
    }

    /// Flags set by the choices on the visible pages before `step`.
    fn flags_before(&self, step: usize) -> Flags {
        let mut flags = Flags::new();
        for s in 0..step.min(self.config.steps.len()) {
            let visible = self.config.steps[s].visible.as_ref().is_none_or(|c| self.holds(c, &flags));
            if !visible {
                continue;
            }
            for (g, group) in self.config.steps[s].groups.iter().enumerate() {
                for (_, choice) in group.choices.iter().enumerate().filter(|(c, _)| self.chosen[s][g][*c]) {
                    flags.extend(choice.flags.iter().cloned());
                }
            }
        }
        flags
    }

    fn type_of(&self, choice: &Choice, flags: &Flags) -> ChoiceType {
        match &choice.kind {
            ChoiceKind::Fixed(ty) => *ty,
            ChoiceKind::Depends { default, patterns } => {
                patterns.iter().find(|(cond, _)| self.holds(cond, flags)).map_or(*default, |(_, ty)| *ty)
            }
        }
    }

    fn holds(&self, cond: &Condition, flags: &Flags) -> bool {
        match cond {
            Condition::All(parts) => parts.iter().all(|c| self.holds(c, flags)),
            Condition::Any(parts) => parts.iter().any(|c| self.holds(c, flags)),
            // An unset flag compares equal to "": `value=""` tests that it was never set.
            Condition::Flag { name, value } => flags.get(name).map_or("", String::as_str) == value,
            Condition::File { path, state } => {
                let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
                self.plugins.get(&name).copied().unwrap_or(FileState::Missing) == *state
            }
            Condition::Version => true,
        }
    }
}
