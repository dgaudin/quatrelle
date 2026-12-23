// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The picture of a Talk conversation: what its server gave, once looked at ([`AvatarLook`]), which
//! conversations have one worth asking for, and the bounds of all of it. Pure, so it builds for
//! wasm.
//!
//! What is hostile here: the picture is chosen by a moderator, who may be a stranger or of another
//! server. An image is named by its content ([`avatar_hash_ok`]); an emoji is drawn by Quatrelle
//! itself, never from the drawing (an SVG) that carries it, and is one a reaction could be.

use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation as _;

use super::super::teams::{ChatKind, reactable};
use super::TalkRoom;

/// The most bytes an avatar's answer is read for, and an SVG's.
pub const AVATAR_MAX: usize = 2 << 20;
pub const AVATAR_SVG: usize = 64 << 10;
/// How big it is kept and drawn from, on a side, in pixels.
pub const AVATAR_SIDE: u32 = 128;
/// The most being asked of a server at once, for an account.
pub const AVATARS_AT_ONCE: usize = 2;
/// The most kept in an account's copy, and the most bytes they take.
pub const AVATARS_KEPT: usize = 600;
pub const AVATARS_BYTES: usize = 32 << 20;
/// How long one is believed in a conversation of two, in seconds: its version may not follow a
/// change of the other person's photo.
pub const AVATAR_FOR: i64 = 86_400;
/// The longest version of an avatar, in bytes.
pub const AVATAR_VERSION: usize = 64;
/// The longest emoji looked at, in bytes, its joiners among them.
const AVATAR_EMOJI: usize = 256;

/// What a conversation's avatar is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "look", rename_all = "camelCase")]
pub enum AvatarLook {
    /// An image, by the SHA-256 of its content.
    Image { hash: String },
    /// One emoji, that the window draws.
    Emoji { emoji: String },
    /// None that can be shown: the conversation keeps the drawing of its kind.
    #[default]
    None,
}

impl AvatarLook {
    /// Whether it is as it can be: the hash of an image, an emoji alone.
    pub fn sound(&self) -> bool {
        match self {
            AvatarLook::Image { hash } => avatar_hash_ok(hash),
            AvatarLook::Emoji { emoji } => emoji_alone(emoji).is_some_and(|e| e == *emoji),
            AvatarLook::None => true,
        }
    }
}

/// The emoji `text` is, the spaces around it aside: one character as it is shown, that a reaction
/// could be. None for a word, two of them, or nothing. Whether it is drawn as an emoji, the window
/// says.
pub fn emoji_alone(text: &str) -> Option<&str> {
    // Long before a stranger's text is cut into characters.
    let text = Some(text.trim()).filter(|t| t.len() <= AVATAR_EMOJI)?;
    let mut shown = text.graphemes(true);
    let one = shown.next().filter(|_| shown.next().is_none())?;
    reactable(one).then_some(one)
}

/// Whether `hash` is a SHA-256 as it names an image here: 64 lower-case hexadecimal digits (it goes
/// into the name of a file of the copy).
pub fn avatar_hash_ok(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Whether `version` could be the version of an avatar: 1 to [`AVATAR_VERSION`] characters of
/// `A-Za-z0-9._-`. It is only compared, never read.
pub fn avatar_version_ok(version: &str) -> bool {
    (1..=AVATAR_VERSION).contains(&version.len()) && version.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

impl TalkRoom {
    /// Whether it has an avatar worth asking for, on a server that has them (`avatars`): one that
    /// was chosen, or the photo of the other person of a conversation of two. The others' is the
    /// drawing of their kind, which Quatrelle has its own of.
    pub fn pictured(&self, avatars: bool) -> bool {
        avatars && avatar_version_ok(&self.avatar) && (self.custom_avatar || self.kind == ChatKind::OneOnOne)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_image_is_named_by_its_content_and_an_emoji_is_one() {
        let hash = "0123456789abcdef".repeat(4);
        assert!(AvatarLook::Image { hash: hash.clone() }.sound());
        for bad in [String::new(), hash.to_uppercase(), format!("{hash}0"), "../".repeat(21) + "x", "é".repeat(32)] {
            assert!(!AvatarLook::Image { hash: bad.clone() }.sound(), "{bad:?}");
        }
        assert!(AvatarLook::Emoji { emoji: "\u{1F3D7}\u{FE0F}".into() }.sound());
        for bad in ["", "ab", "\u{202E}\u{1F3D7}", "\u{200B}", &"\u{1F3D7}".repeat(40)] {
            assert!(!AvatarLook::Emoji { emoji: bad.into() }.sound(), "{bad:?}");
        }
        assert!(AvatarLook::None.sound());
        // A family is one emoji of several; two emojis, a word and a script are none.
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        assert_eq!((emoji_alone(family), emoji_alone(" \u{1F3D7} \n")), (Some(family), Some("\u{1F3D7}")));
        for bad in ["\u{1F3D7}\u{1F3D7}", "A", "\u{1F3D7} site", "<script>", &"\u{0301}".repeat(200), &"\u{1F3D7}".repeat(4_000)] {
            assert_eq!(emoji_alone(bad), None, "{bad:?}");
        }
        for look in [AvatarLook::Image { hash }, AvatarLook::Emoji { emoji: "\u{1F3D7}".into() }, AvatarLook::None] {
            assert_eq!(serde_json::from_str::<AvatarLook>(&serde_json::to_string(&look).unwrap()).unwrap(), look);
        }
    }

    #[test]
    fn only_an_avatar_of_its_own_is_worth_asking_for() {
        let room = |kind, custom| TalkRoom { kind, custom_avatar: custom, avatar: "d1f0a2".into(), ..TalkRoom::default() };
        assert!(room(ChatKind::Group, true).pictured(true) && room(ChatKind::OneOnOne, false).pictured(true));
        assert!(!room(ChatKind::Group, false).pictured(true), "the drawing of its kind");
        assert!(!room(ChatKind::Group, true).pictured(false), "a server without avatars");
        for version in ["", "a/b", "a b", "../x", &"a".repeat(AVATAR_VERSION + 1)] {
            assert!(!TalkRoom { avatar: version.into(), ..room(ChatKind::Group, true) }.pictured(true), "{version:?}");
        }
    }
}
