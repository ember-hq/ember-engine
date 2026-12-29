//! What waits for the player's next click, tap or key, because the
//! browser allows it only just after one.

/// What is asked of the browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Fullscreen, which a game may ask for every frame, and may no
    /// longer want.
    Fullscreen,
    /// A copy, a saved file, a file to pick: each is its own.
    Other,
}

/// The asks that wait, in their order.
#[derive(Debug)]
pub struct Waiting<A>(Vec<(Kind, A)>);

impl<A> Default for Waiting<A> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<A> Waiting<A> {
    /// `ask` waits too. Fullscreen waits once, however often it is asked.
    pub fn add(&mut self, kind: Kind, ask: A) {
        if kind == Kind::Fullscreen && self.0.iter().any(|(k, _)| *k == kind) {
            return;
        }
        self.0.push((kind, ask));
    }

    /// Fullscreen is not wanted any more. The others still are.
    pub fn forget_fullscreen(&mut self) {
        self.0.retain(|(kind, _)| *kind != Kind::Fullscreen);
    }

    /// Everything that waits, to be asked now.
    pub fn take(&mut self) -> Vec<(Kind, A)> {
        std::mem::take(&mut self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaving_fullscreen_keeps_the_copy_and_the_save() {
        let mut waiting = Waiting::default();
        waiting.add(Kind::Other, "copy");
        waiting.add(Kind::Fullscreen, "fullscreen");
        waiting.add(Kind::Other, "save");
        waiting.forget_fullscreen();
        assert_eq!(
            waiting.take(),
            [(Kind::Other, "copy"), (Kind::Other, "save")]
        );
        assert!(waiting.take().is_empty());
    }

    #[test]
    fn fullscreen_asked_every_frame_waits_once() {
        let mut waiting = Waiting::default();
        for _ in 0..60 {
            waiting.add(Kind::Fullscreen, "fullscreen");
        }
        waiting.add(Kind::Other, "copy");
        waiting.add(Kind::Other, "copy");
        let kinds: Vec<Kind> = waiting.take().into_iter().map(|(kind, _)| kind).collect();
        assert_eq!(kinds, [Kind::Fullscreen, Kind::Other, Kind::Other]);
    }
}
