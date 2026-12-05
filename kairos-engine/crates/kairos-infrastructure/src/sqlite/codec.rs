//! Traduction entre types du domaine et valeurs stockées (textes courts et stables).
//! Ces chaînes sont un format de stockage : ne pas les renommer sans migration.

use kairos_domain::{ClipTrigger, EventSource, GameEventKind, InputKey};
use thiserror::Error;

#[derive(Debug, Error)]
#[error("valeur stockée inconnue : {0}")]
pub struct CodecError(pub String);

pub fn encode_kind(kind: &GameEventKind) -> String {
    match kind {
        GameEventKind::Kill { streak } => format!("kill:{streak}"),
        GameEventKind::Death => "death".into(),
        GameEventKind::Assist => "assist".into(),
        GameEventKind::Objective(name) => format!("objective:{name}"),
        GameEventKind::RoundEnd { won } => format!("round_end:{}", u8::from(*won)),
        GameEventKind::MatchEnd { won } => format!("match_end:{}", u8::from(*won)),
        GameEventKind::Bookmark => "bookmark".into(),
    }
}

pub fn decode_kind(tag: &str) -> Result<GameEventKind, CodecError> {
    let (head, arg) = tag.split_once(':').unwrap_or((tag, ""));
    let flag = || match arg {
        "1" => Ok(true),
        "0" => Ok(false),
        _ => Err(CodecError(tag.to_string())),
    };
    Ok(match head {
        "kill" => GameEventKind::Kill {
            streak: arg.parse().map_err(|_| CodecError(tag.to_string()))?,
        },
        "death" => GameEventKind::Death,
        "assist" => GameEventKind::Assist,
        "objective" => GameEventKind::Objective(arg.to_string()),
        "round_end" => GameEventKind::RoundEnd { won: flag()? },
        "match_end" => GameEventKind::MatchEnd { won: flag()? },
        "bookmark" => GameEventKind::Bookmark,
        _ => return Err(CodecError(tag.to_string())),
    })
}

pub fn encode_trigger(t: &ClipTrigger) -> String {
    match t {
        ClipTrigger::Hotkey => "hotkey".into(),
        ClipTrigger::Voice => "voice".into(),
        ClipTrigger::Remote => "remote".into(),
        ClipTrigger::Match => "match".into(),
        ClipTrigger::Auto(kind) => format!("auto/{}", encode_kind(kind)),
    }
}

pub fn decode_trigger(tag: &str) -> Result<ClipTrigger, CodecError> {
    Ok(match tag {
        "hotkey" => ClipTrigger::Hotkey,
        "voice" => ClipTrigger::Voice,
        "remote" => ClipTrigger::Remote,
        "match" => ClipTrigger::Match,
        _ => match tag.strip_prefix("auto/") {
            Some(kind) => ClipTrigger::Auto(decode_kind(kind)?),
            None => return Err(CodecError(tag.to_string())),
        },
    })
}

pub fn encode_source(s: EventSource) -> &'static str {
    match s {
        EventSource::GameApi => "api",
        EventSource::Vision => "vision",
        EventSource::User => "user",
    }
}

pub fn decode_source(tag: &str) -> Result<EventSource, CodecError> {
    match tag {
        "api" => Ok(EventSource::GameApi),
        "vision" => Ok(EventSource::Vision),
        "user" => Ok(EventSource::User),
        _ => Err(CodecError(tag.to_string())),
    }
}

/// Clavier : code VK (0–0xFFFF). Souris : valeurs négatives réservées.
pub fn encode_key(k: InputKey) -> i64 {
    match k {
        InputKey::Keyboard(vk) => i64::from(vk),
        InputKey::MouseLeft => -1,
        InputKey::MouseRight => -2,
        InputKey::MouseMiddle => -3,
        InputKey::MouseX1 => -4,
        InputKey::MouseX2 => -5,
    }
}

pub fn decode_key(v: i64) -> Result<InputKey, CodecError> {
    Ok(match v {
        -1 => InputKey::MouseLeft,
        -2 => InputKey::MouseRight,
        -3 => InputKey::MouseMiddle,
        -4 => InputKey::MouseX1,
        -5 => InputKey::MouseX2,
        vk => InputKey::Keyboard(u16::try_from(vk).map_err(|_| CodecError(v.to_string()))?),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_roundtrips() {
        for k in [
            GameEventKind::Kill { streak: 5 },
            GameEventKind::Death,
            GameEventKind::Assist,
            GameEventKind::Objective("baron:volé".into()),
            GameEventKind::RoundEnd { won: true },
            GameEventKind::MatchEnd { won: false },
            GameEventKind::Bookmark,
        ] {
            assert_eq!(decode_kind(&encode_kind(&k)).unwrap(), k);
            let t = ClipTrigger::Auto(k);
            assert_eq!(decode_trigger(&encode_trigger(&t)).unwrap(), t);
        }
    }
}
