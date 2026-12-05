//! Touches pressées pendant l'enregistrement. Stockées comme des événements horodatés
//! (quelques octets chacun) et dessinées seulement à l'export : rien n'est gravé dans la vidéo.

use crate::time::Timestamp;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InputKey {
    /// Code de touche virtuel (VK_* sous Windows).
    Keyboard(u16),
    MouseLeft,
    MouseRight,
    MouseMiddle,
    MouseX1,
    MouseX2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputAction {
    Down,
    Up,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputEvent {
    pub at: Timestamp,
    pub key: InputKey,
    pub action: InputAction,
}
