//! Volume groups (ADR-157): what a game's sound is mixed by.
//!
//! A [`Mix`] is the game's own: groups with a volume, each in another or
//! straight under the master, and the files that belong to each. A
//! [`Levels`] is a mix and the volumes the person playing set over it. A
//! server keeps one, and every backend works out what is heard with it,
//! so desktop and web agree.

use crate::mixer::unit;

/// Where looped sounds go when nothing else says.
pub const MUSIC: &str = "music";
/// Where every other sound goes when nothing else says.
pub const EFFECTS: &str = "effects";
/// Speech.
pub const VOICE: &str = "voice";

/// The groups every mix has, listed or not.
const BUILT_IN: [&str; 3] = [MUSIC, EFFECTS, VOICE];

/// The most groups in one mix, the built-in three included.
pub const MAX_GROUPS: usize = 16;

/// The most effects in one group.
pub const MAX_EFFECTS: usize = 4;

/// What a group's sounds go through.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum SoundEffect {
    /// The sound again `seconds` later, `mix` times as loud; each echo
    /// is followed by one `feedback` times as loud.
    Echo {
        seconds: f32,
        feedback: f32,
        mix: f32,
    },
    /// Takes away what is higher than `hertz`.
    LowPass { hertz: f32 },
    /// Takes away what is lower than `hertz`.
    HighPass { hertz: f32 },
}

impl SoundEffect {
    /// What is wrong with its numbers.
    fn check(self) -> Result<(), &'static str> {
        match self {
            Self::Echo {
                seconds,
                feedback,
                mix,
            } => {
                if !(0.01..=2.0).contains(&seconds) {
                    return Err("an echo's `seconds` are 0.01 to 2");
                }
                if !(0.0..=0.95).contains(&feedback) {
                    return Err("an echo's `feedback` is 0 to 0.95");
                }
                if !(0.0..=1.0).contains(&mix) {
                    return Err("an echo's `mix` is 0 to 1");
                }
                Ok(())
            }
            Self::LowPass { hertz } | Self::HighPass { hertz } => (10.0..=20_000.0)
                .contains(&hertz)
                .then_some(())
                .ok_or("a filter's `hertz` are 10 to 20000"),
        }
    }
}

/// Turn a group down while anything sounds in another.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Ducking {
    pub lower: String,
    pub under: String,
    /// What is left of `lower`'s volume, 0 to 1.
    pub to: f32,
    /// Seconds to get there.
    pub attack: f32,
    /// Seconds to come back.
    pub release: f32,
}

impl Ducking {
    /// `lower` at `to` times its volume under `under`, there in 0.1 s
    /// and back in 0.5.
    pub fn new(lower: impl Into<String>, under: impl Into<String>, to: f32) -> Self {
        Self {
            lower: lower.into(),
            under: under.into(),
            to,
            attack: 0.1,
            release: 0.5,
        }
    }

    pub fn times(mut self, attack: f32, release: f32) -> Self {
        self.attack = attack;
        self.release = release;
        self
    }
}

/// One volume group.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct SoundGroup {
    pub name: String,
    /// The designed level, 0 to 1.
    pub volume: f32,
    /// The group it is part of; `None`: straight under the master.
    pub parent: Option<String>,
    /// How far, in pixels, its sounds are heard at full volume.
    pub near: f32,
    /// How far they are heard at all; 0: they have no place, unless the
    /// group it is part of gives one.
    pub reach: f32,
    /// What its sounds go through, in order.
    pub effects: Vec<SoundEffect>,
}

impl SoundGroup {
    /// A group at full volume, straight under the master.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            volume: 1.0,
            parent: None,
            near: 0.0,
            reach: 0.0,
            effects: Vec::new(),
        }
    }

    pub fn volume(mut self, volume: f32) -> Self {
        self.volume = unit(volume);
        self
    }

    /// Full volume within `near` pixels, silent from `reach` on.
    pub fn heard(mut self, near: f32, reach: f32) -> Self {
        self.near = near.max(0.0);
        self.reach = reach.max(0.0);
        self
    }

    /// One more effect, after those it has.
    pub fn effect(mut self, effect: SoundEffect) -> Self {
        self.effects.push(effect);
        self
    }

    pub fn parent(mut self, parent: impl Into<String>) -> Self {
        self.parent = Some(parent.into());
        self
    }
}

/// A game's volume groups and which files play in which.
#[derive(Debug, Clone, PartialEq)]
pub struct Mix {
    groups: Vec<SoundGroup>,
    /// A file, or a folder ending in `/`, and its group.
    clips: Vec<(String, String)>,
    ducking: Vec<Ducking>,
}

impl Default for Mix {
    /// `music`, `effects` and `voice` at full volume.
    fn default() -> Self {
        Self {
            groups: BUILT_IN.iter().map(|n| SoundGroup::new(*n)).collect(),
            clips: Vec::new(),
            ducking: Vec::new(),
        }
    }
}

impl Mix {
    /// A mix of `groups`, the built-in ones added when not listed, and
    /// `clips`: files or folders and the group each plays in. Or what is
    /// wrong with it.
    pub fn new(mut groups: Vec<SoundGroup>, clips: Vec<(String, String)>) -> Result<Self, String> {
        for name in BUILT_IN {
            if !groups.iter().any(|g| g.name == name) {
                groups.push(SoundGroup::new(name));
            }
        }
        if groups.len() > MAX_GROUPS {
            return Err(format!(
                "{} groups, and there can be {MAX_GROUPS} (music, effects and voice among them)",
                groups.len()
            ));
        }
        for (i, group) in groups.iter().enumerate() {
            if group.name.is_empty() {
                return Err("a group has no name".into());
            }
            if groups[..i].iter().any(|g| g.name == group.name) {
                return Err(format!("group `{}` is there twice", group.name));
            }
            if group.effects.len() > MAX_EFFECTS {
                return Err(format!(
                    "group `{}`: there can be {MAX_EFFECTS} effects",
                    group.name
                ));
            }
            for effect in &group.effects {
                effect
                    .check()
                    .map_err(|e| format!("group `{}`: {e}", group.name))?;
            }
        }
        let find = |name: &str| groups.iter().find(|g| g.name == name);
        for group in &groups {
            let mut at = group;
            for _ in 0..=groups.len() {
                let Some(parent) = &at.parent else { break };
                at = find(parent)
                    .ok_or_else(|| format!("group `{}`: there is no group `{parent}`", at.name))?;
            }
            if at.parent.is_some() {
                return Err(format!("group `{}` is part of itself", group.name));
            }
        }
        for (path, group) in &clips {
            if find(group).is_none() {
                return Err(format!("`{path}`: there is no group `{group}`"));
            }
        }
        Ok(Self {
            groups,
            clips,
            ducking: Vec::new(),
        })
    }

    /// This mix with `ducking` too, or what is wrong with a rule.
    pub fn ducked(mut self, ducking: Vec<Ducking>) -> Result<Self, String> {
        for rule in &ducking {
            let said =
                |what: &str| format!("ducking `{}` under `{}`: {what}", rule.lower, rule.under);
            for name in [&rule.lower, &rule.under] {
                if self.group(name).is_none() {
                    return Err(said(&format!("there is no group `{name}`")));
                }
            }
            // A sound would else turn itself down.
            let inside = std::iter::successors(self.group(&rule.under), |g| {
                g.parent.as_deref().and_then(|p| self.group(p))
            })
            .any(|g| g.name == rule.lower);
            if inside {
                return Err(said("`under` is part of `lower`"));
            }
            if !(0.0..=1.0).contains(&rule.to) {
                return Err(said("`to` is 0 to 1"));
            }
            if ![rule.attack, rule.release]
                .iter()
                .all(|s| (0.0..=60.0).contains(s))
            {
                return Err(said("`attack` and `release` are seconds, up to 60"));
            }
        }
        self.ducking = ducking;
        Ok(self)
    }

    pub fn ducking(&self) -> &[Ducking] {
        &self.ducking
    }

    pub fn groups(&self) -> &[SoundGroup] {
        &self.groups
    }

    pub fn group(&self, name: &str) -> Option<&SoundGroup> {
        self.groups.iter().find(|g| g.name == name)
    }

    /// How far `group`'s sounds are heard, as `(near, reach)`: its own,
    /// else that of the nearest group it is part of that says. A reach
    /// of 0 is no place.
    pub fn hearing(&self, group: &str) -> (f32, f32) {
        let mut at = self.group(group);
        while let Some(group) = at {
            if group.reach > 0.0 {
                return (group.near, group.reach);
            }
            at = group.parent.as_deref().and_then(|p| self.group(p));
        }
        (0.0, 0.0)
    }

    /// The group a sound plays in: the one asked for, else the one the
    /// mix's files give `path` (the longest match), else `music` for a
    /// loop and `effects` for the rest. A group that is not there says
    /// nothing.
    pub fn group_of(&self, asked: Option<&str>, path: Option<&str>, looped: bool) -> &str {
        if let Some(group) = asked.and_then(|n| self.group(n)) {
            return &group.name;
        }
        let listed = path.and_then(|path| {
            self.clips
                .iter()
                .filter(|(at, _)| {
                    at == path || (at.ends_with('/') && path.starts_with(at.as_str()))
                })
                .max_by_key(|(at, _)| at.len())
        });
        match listed {
            Some((_, group)) => group,
            None if looped => MUSIC,
            None => EFFECTS,
        }
    }
}

/// A [`Mix`] and the volumes the person playing set over it, which stay
/// when the mix changes.
#[derive(Debug, Clone, Default)]
pub struct Levels {
    mix: Mix,
    player: Vec<(String, f32)>,
}

impl Levels {
    pub fn mix(&self) -> &Mix {
        &self.mix
    }

    pub fn set_mix(&mut self, mix: Mix) {
        self.mix = mix;
    }

    /// The player's volume of `group`: 1 until set.
    pub fn player(&self, group: &str) -> f32 {
        self.player
            .iter()
            .find(|(name, _)| name == group)
            .map_or(1.0, |(_, v)| *v)
    }

    pub fn set_player(&mut self, group: &str, volume: f32) {
        let volume = unit(volume);
        match self.player.iter_mut().find(|(name, _)| name == group) {
            Some(entry) => entry.1 = volume,
            None => self.player.push((group.into(), volume)),
        }
    }

    /// What a sound of `group` is multiplied by: the group's volume and
    /// the player's, and those of every group it is part of. A group the
    /// mix no longer has counts as `effects`.
    pub fn gain(&self, group: &str) -> f32 {
        let mut at = self.mix.group(group).or_else(|| self.mix.group(EFFECTS));
        let mut gain = 1.0;
        // A mix has no group inside itself, so this ends.
        while let Some(group) = at {
            gain *= group.volume * self.player(&group.name);
            at = group.parent.as_deref().and_then(|p| self.mix.group(p));
        }
        gain
    }
}

/// How a sound is played ([`AudioServer::play_with`](crate::AudioServer::play_with)).
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct PlayOptions<'a> {
    /// 0 to 1, before the group and the master.
    pub volume: f32,
    /// 1 is as recorded. A loop plays as recorded.
    pub pitch: f32,
    pub looped: bool,
    /// The group asked for.
    pub group: Option<&'a str>,
    /// The file in the project, which the mix may give a group.
    pub path: Option<&'a str>,
    /// Where it starts from, as `(volume factor, pan)`
    /// ([`AudioServer::set_placement`](crate::AudioServer::set_placement)).
    pub placement: Option<(f32, f32)>,
}

impl Default for PlayOptions<'_> {
    fn default() -> Self {
        Self {
            volume: 1.0,
            pitch: 1.0,
            looped: false,
            group: None,
            path: None,
            placement: None,
        }
    }
}

impl<'a> PlayOptions<'a> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn volume(mut self, volume: f32) -> Self {
        self.volume = volume;
        self
    }

    pub fn pitch(mut self, pitch: f32) -> Self {
        self.pitch = pitch;
        self
    }

    pub fn looped(mut self, looped: bool) -> Self {
        self.looped = looped;
        self
    }

    /// An empty name asks for none.
    pub fn group(mut self, group: &'a str) -> Self {
        self.group = (!group.is_empty()).then_some(group);
        self
    }

    pub fn placement(mut self, placement: Option<(f32, f32)>) -> Self {
        self.placement = placement;
        self
    }

    pub fn path(mut self, path: &'a str) -> Self {
        self.path = (!path.is_empty()).then_some(path);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(a: &str, b: &str) -> (String, String) {
        (a.into(), b.into())
    }

    #[test]
    fn a_mix_always_has_the_three_groups() {
        let mix = Mix::new(vec![SoundGroup::new("cave").parent("effects")], vec![]).unwrap();
        for name in ["music", "effects", "voice", "cave"] {
            assert!(mix.group(name).is_some(), "{name}");
        }
        assert_eq!(Mix::new(vec![], vec![]).unwrap(), Mix::default());
    }

    #[test]
    fn a_wrong_mix_says_what_is_wrong() {
        let wrong = |groups, clips| Mix::new(groups, clips).unwrap_err();
        let twice = vec![SoundGroup::new("a"), SoundGroup::new("a")];
        assert!(wrong(twice, vec![]).contains("twice"));
        let lost = vec![SoundGroup::new("a").parent("b")];
        assert!(wrong(lost, vec![]).contains("no group `b`"));
        let ring = vec![
            SoundGroup::new("a").parent("b"),
            SoundGroup::new("b").parent("a"),
        ];
        assert!(wrong(ring, vec![]).contains("part of itself"));
        assert!(wrong(vec![], vec![pair("a.wav", "x")]).contains("no group `x`"));
        let many = (0..14).map(|i| SoundGroup::new(format!("g{i}"))).collect();
        assert!(wrong(many, vec![]).contains("17 groups"));
    }

    #[test]
    fn a_sound_is_in_the_group_asked_for_then_the_files_then_by_kind() {
        let mix = Mix::new(
            vec![SoundGroup::new("cave")],
            vec![
                pair("sounds/", "voice"),
                pair("sounds/drip.wav", "cave"),
                pair("sounds/music/", "music"),
            ],
        )
        .unwrap();
        let of = |asked, path, looped| mix.group_of(asked, path, looped);
        assert_eq!(of(Some("cave"), Some("sounds/a.wav"), false), "cave");
        assert_eq!(of(Some("none"), Some("sounds/a.wav"), false), "voice");
        assert_eq!(of(None, Some("sounds/drip.wav"), false), "cave");
        assert_eq!(of(None, Some("sounds/music/a.ogg"), false), "music");
        assert_eq!(of(None, Some("other.wav"), true), "music");
        assert_eq!(of(None, None, false), "effects");
        // A folder ends in `/`: `soundsx` is not in `sounds/`.
        assert_eq!(of(None, Some("soundsx/a.wav"), false), "effects");
    }

    #[test]
    fn what_is_heard_is_the_file_and_the_player_up_the_chain() {
        let mut levels = Levels::default();
        levels.set_player("cave", 0.5);
        levels.set_mix(
            Mix::new(
                vec![
                    SoundGroup::new("effects").volume(0.8),
                    SoundGroup::new("cave").volume(0.5).parent("effects"),
                ],
                vec![],
            )
            .unwrap(),
        );
        // Set before the mix came: it stays.
        assert_eq!(levels.gain("cave"), 0.5 * 0.5 * 0.8);
        levels.set_player("effects", 0.5);
        assert_eq!(levels.gain("effects"), 0.4);
        assert_eq!(levels.gain("gone"), 0.4, "as effects");
        assert_eq!(levels.gain("music"), 1.0);
        levels.set_player("music", 7.0);
        assert_eq!(levels.player("music"), 1.0);
    }
}
