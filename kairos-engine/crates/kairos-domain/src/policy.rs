//! Règles de décision : quand garder un clip tout seul, et comment l'appeler.

use crate::event::{GameEvent, GameEventKind};
use crate::time::{Span, Timestamp};

/// Réglages de l'auto-clip, choisis par l'utilisateur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoClipPolicy {
    pub enabled: bool,
    /// Garder à partir de ce nombre de kills d'affilée (ex. 3 = à partir du triple).
    pub min_streak: u8,
    pub on_objectives: bool,
    /// Temps gardé avant le premier événement du moment.
    pub pre_roll: Span,
    /// Temps attendu après le dernier événement avant de sauvegarder (laisse l'action finir).
    pub post_roll: Span,
    /// Longueur maximale d'un clip automatique.
    pub max_length: Span,
}

impl Default for AutoClipPolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            min_streak: 3,
            on_objectives: false,
            pre_roll: Span::from_secs(15),
            post_roll: Span::from_secs(5),
            max_length: Span::from_secs(90),
        }
    }
}

/// Un clip automatique en attente : on attend la fin de l'action avant de l'écrire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingAutoClip {
    pub first_at: Timestamp,
    pub fire_at: Timestamp,
    pub best: GameEventKind,
}

impl PendingAutoClip {
    /// Durée à prendre dans le buffer au moment de l'écriture.
    #[must_use]
    pub fn length(&self, policy: &AutoClipPolicy) -> Span {
        let wanted = self.fire_at.since(self.first_at) + policy.pre_roll;
        wanted.min(policy.max_length)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutoClipDecision {
    Ignore,
    /// Nouveau moment : écrire à `fire_at`.
    Schedule(PendingAutoClip),
    /// L'action continue : on repousse l'écriture et on garde le meilleur événement.
    Extend(PendingAutoClip),
}

impl AutoClipPolicy {
    #[must_use]
    pub fn qualifies(&self, kind: &GameEventKind) -> bool {
        self.enabled
            && match kind {
                GameEventKind::Kill { streak } => *streak >= self.min_streak,
                GameEventKind::Objective(_) => self.on_objectives,
                _ => false,
            }
    }

    #[must_use]
    pub fn evaluate(
        &self,
        event: &GameEvent,
        pending: Option<&PendingAutoClip>,
    ) -> AutoClipDecision {
        let still_open = pending.filter(|p| event.at <= p.fire_at);
        // Un kill pendant un moment en cours prolonge le clip même s'il ne qualifie pas seul.
        let extends = still_open.is_some() && matches!(event.kind, GameEventKind::Kill { .. });
        if !self.qualifies(&event.kind) && !extends {
            return AutoClipDecision::Ignore;
        }
        let fire_at = event.at + self.post_roll;
        match still_open {
            Some(p) => AutoClipDecision::Extend(PendingAutoClip {
                first_at: p.first_at,
                fire_at,
                best: better(&p.best, &event.kind).clone(),
            }),
            None => AutoClipDecision::Schedule(PendingAutoClip {
                first_at: event.at,
                fire_at,
                best: event.kind.clone(),
            }),
        }
    }
}

fn rank(kind: &GameEventKind) -> u8 {
    match kind {
        GameEventKind::Kill { streak } => 10 + (*streak).min(5),
        GameEventKind::Objective(_) => 8,
        GameEventKind::MatchEnd { won: true } => 7,
        GameEventKind::RoundEnd { won: true } => 5,
        GameEventKind::Bookmark => 4,
        GameEventKind::Assist => 3,
        _ => 0,
    }
}

fn better<'a>(a: &'a GameEventKind, b: &'a GameEventKind) -> &'a GameEventKind {
    if rank(b) > rank(a) {
        b
    } else {
        a
    }
}

/// Titre proposé pour un clip, à partir des événements qu'il contient.
#[derive(Debug, Clone, Copy)]
pub struct ClipTitle;

impl ClipTitle {
    pub const FALLBACK: &'static str = "Moment gardé";

    #[must_use]
    pub fn suggest<'a>(events: impl IntoIterator<Item = &'a GameEvent>) -> String {
        events
            .into_iter()
            .map(|e| &e.kind)
            .filter(|k| rank(k) > 0)
            .max_by_key(|k| rank(k))
            .map_or_else(|| Self::FALLBACK.to_string(), GameEventKind::label)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::EventSource;

    fn ev(s: i64, kind: GameEventKind) -> GameEvent {
        GameEvent {
            at: Timestamp::from_millis(s * 1000),
            kind,
            source: EventSource::Vision,
        }
    }

    #[test]
    fn single_kill_does_not_trigger() {
        let p = AutoClipPolicy::default();
        assert_eq!(
            p.evaluate(&ev(1, GameEventKind::Kill { streak: 1 }), None),
            AutoClipDecision::Ignore
        );
    }

    #[test]
    fn triple_then_quadra_extends_the_same_clip() {
        let p = AutoClipPolicy::default();
        let AutoClipDecision::Schedule(first) =
            p.evaluate(&ev(10, GameEventKind::Kill { streak: 3 }), None)
        else {
            panic!("le triple doit déclencher");
        };
        let AutoClipDecision::Extend(ext) =
            p.evaluate(&ev(13, GameEventKind::Kill { streak: 4 }), Some(&first))
        else {
            panic!("le quadra doit prolonger");
        };
        assert_eq!(ext.first_at, first.first_at);
        assert_eq!(ext.best, GameEventKind::Kill { streak: 4 });
        assert_eq!(ext.fire_at, Timestamp::from_millis(18_000));
        // 15 s avant + 8 s d'action
        assert_eq!(ext.length(&p), Span::from_secs(23));
    }

    #[test]
    fn event_after_deadline_starts_a_new_clip() {
        let p = AutoClipPolicy::default();
        let AutoClipDecision::Schedule(first) =
            p.evaluate(&ev(10, GameEventKind::Kill { streak: 3 }), None)
        else {
            panic!();
        };
        assert!(matches!(
            p.evaluate(&ev(40, GameEventKind::Kill { streak: 3 }), Some(&first)),
            AutoClipDecision::Schedule(_)
        ));
    }

    #[test]
    fn length_is_capped() {
        let p = AutoClipPolicy {
            max_length: Span::from_secs(20),
            ..AutoClipPolicy::default()
        };
        let pending = PendingAutoClip {
            first_at: Timestamp::ZERO,
            fire_at: Timestamp::from_millis(60_000),
            best: GameEventKind::Bookmark,
        };
        assert_eq!(pending.length(&p), Span::from_secs(20));
    }

    #[test]
    fn title_picks_the_best_event() {
        let events = [
            ev(1, GameEventKind::Kill { streak: 1 }),
            ev(2, GameEventKind::Death),
            ev(3, GameEventKind::Kill { streak: 4 }),
            ev(4, GameEventKind::Objective("baron".into())),
        ];
        assert_eq!(ClipTitle::suggest(&events), "Quadra kill");
        assert_eq!(
            ClipTitle::suggest(&[ev(1, GameEventKind::Death)]),
            ClipTitle::FALLBACK
        );
    }
}
