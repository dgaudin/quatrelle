// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is supposed of Teams with someone of another organisation, and only here: someone says it in a
//! post or a forum, or nothing says it, and no real account has confirmed it yet. (What Microsoft
//! writes in its reference isn't here: the code follows it.) Each says who says it, and the line of
//! `quatrelle-cli teams check --outside` (`docs/teams.md`, section 11) that will tell, or what is to be
//! tried by hand. One that proves wrong is put right here, and nowhere else.
//!
//! The fake Graph of `net` can be told to answer either way (`FakeOutside`): the code that goes by one
//! of these is tried with both.

/// What tells Graph the organisation of an address typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypedBy {
    /// The address's own domain, as it is: nothing more is asked of anyone.
    Domain,
    /// The organisation's id, which Microsoft's public sign-in page of that domain gives
    /// (`login.microsoftonline.com/<domain>/v2.0/.well-known/openid-configuration`): foreseen, not
    /// written (`net`'s `organisation_of` refuses it).
    Id,
}

/// How a conversation is begun with an address typed. Said by a post (heusser.pro, "How to resolve
/// external user id by email address", September 2026): the address and its domain are enough; Microsoft
/// shows both ids. The check: `conversation, by address and domain`; `no (HTTP 400 …)` or `404` there,
/// for someone known to use Teams, makes this [`TypedBy::Id`].
pub const TYPED_BY: TypedBy = TypedBy::Domain;

/// Whether the `@` of an address is percent-encoded inside `users('…')`, like all the rest. Said by
/// nobody. The check: `conversation, by address with its at sign unencoded`, which is only asked after a
/// 400: `yes` there makes this `false`.
pub const AT_ENCODED: bool = true;

/// Whether a refusal to begin a conversation with someone outside is about them: one of the two
/// organisations refuses the other, they have no Teams, or their domain no organisation. Said by the
/// same post: one answer, a 403, for all of these; so all of them are said together. A 404 is taken the
/// same way. The check: `conversation, by address and domain: no (HTTP …)`, for an address nobody has.
pub fn refused_outside(status: u16) -> bool {
    matches!(status, 403 | 404)
}

/// Whether a group can be begun with people outside among the others, each an `owner`. Microsoft writes
/// the rule, and gives no example. To be tried: a group made with one. `false`: only one person outside
/// at a time.
pub const IN_GROUPS: bool = true;

/// Whether someone outside may have to accept before they can answer, which is then said under the
/// conversation's name. Microsoft's help says so of Teams. To be tried: a first message, and what the
/// other person sees. (Whether that message is taken before they accept, nobody says, and nothing here goes
/// by it: it is sent at once, and Teams refusing it, it is "Not sent", with Retry for once they have. The
/// check, with `--say`: `message sent`.)
pub const MAY_HAVE_TO_ACCEPT: bool = true;

/// Whether an address of `domain` is a personal one: Graph documents no way to begin a conversation with
/// a personal Teams account, so nothing is asked, and Teams itself or a mail is offered. The check, with
/// a personal address: `conversation, by address and domain`.
pub fn personal(domain: &str) -> bool {
    crate::lookalike::is_mail_service(domain)
}

/// Where a conversation is begun in Teams itself. Microsoft documents it for people of the organisation.
/// To be tried: the link opened with an address outside.
pub const NEW_CHAT_LINK: &str = "https://teams.microsoft.com/l/chat/0/0";

/// Whether the address Graph gives a member of another organisation (`email`) is one that organisation has
/// proven to be its own. Said by nobody: it may be whatever its directory says of them. So nobody is taken for
/// whom an address typed names because they show it, and someone outside who shows an address of the user's own
/// organisation is said not to be of it. The check: `conversation, their address is the one typed: no (at the
/// same domain: no)`, for the sign-in address of a test account whose organisation gave it a mail address
/// elsewhere, says that it isn't proven. `true` would only make the last of these impossible: an address typed
/// is for Graph to say whose it is, whatever this says.
pub const ADDRESS_PROVEN: bool = false;

/// Whether the members of a conversation another organisation made, which `/members` doesn't give
/// (Microsoft writes that), come with the conversation itself (`$expand=members`), where nothing says they
/// don't. Nor does Microsoft write how `/members` says so: by a refusal, or by a list of the user alone, which is
/// taken for one. The check: `outside chat, members by /members` (`yes (1: …; you among them yes)` is such a
/// list), then `outside chat, members by $expand`. `false`: they are known by their messages alone.
pub const MEMBERS_BY_EXPAND: bool = true;

/// Whether the organisation a conversation carries (`tenantId`) is that of whoever began it. Microsoft's reference
/// says only that it was created there, and nothing of one between two organisations. Gone by where it is the user's
/// own ([`made_here`]): only such a one is taken for one they asked for, its answer lost, and accepted; and a list of
/// the user alone is all of its members. Were it wrong, a conversation someone outside began could carry the user's
/// organisation: it would come in without its barrier after such a loss, or not be marked External. The check, on two
/// conversations: `outside chat: yes (…, made in another organisation yes, …)` for one they began, `no` for one the
/// user began with them; `no` for both makes this `false`: nothing is then proven by it.
pub const MADE_BY_ITS_TENANT: bool = true;

/// Whether a conversation that carries the organisation `tenant` was begun in the user's, `ours`
/// ([`MADE_BY_ITS_TENANT`]); never while either isn't known.
pub fn made_here(tenant: Option<&str>, ours: &str) -> bool {
    MADE_BY_ITS_TENANT && !ours.is_empty() && tenant.is_some_and(|t| t.eq_ignore_ascii_case(ours))
}

/// How the presence of people outside is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresenceOutside {
    /// Not at all.
    Never,
    /// In a request of its own: refused once, no longer asked for until Quatrelle starts again.
    Apart,
    /// With everyone's.
    Together,
}

/// Whether one person Graph doesn't know fails everyone's presence. Said by nobody: they are asked for
/// apart, so that colleagues keep theirs. The check: `presence, theirs alone`, and `presence, with
/// yours: yes (2 of 2)`, which allows [`PresenceOutside::Together`].
pub const PRESENCE: PresenceOutside = PresenceOutside::Apart;

/// Whether the photo of someone outside is asked for: Microsoft's page knows the directory only. The
/// check: `photo: yes` makes this `true`.
pub const PHOTOS: bool = false;

/// Whether a file refused to someone outside can be shared with them once on OneDrive's own page, after
/// which Graph shares with them: they are a guest of the organisation from then on. Said by one question
/// left unanswered on Microsoft's forum (6031420, October 2026): Graph refuses who isn't invited yet, `400`
/// with `sharingFailed` inside. The check: `file, shared by /invite: no (HTTP 400 …)`, then the same run
/// again once something was shared with them on that page. `false`: only a mail is offered.
pub const SHARED_ONCE_ON_THE_WEB: bool = true;

/// The field of a file's description that has the address of its page, where it can be shared. To be tried:
/// what that page offers.
pub const FILE_PAGE: &str = "webUrl";

/// Whether a file on another organisation's OneDrive can be had through Graph. Said by four questions on
/// Microsoft's forum: 403 or 404, though the browser opens it. The check: `outside file, its content`. `true`:
/// **Open** is offered again beside **Open in browser**.
pub const FOREIGN_FILES: bool = false;

/// Where a conversation says the link its meeting is joined by. Microsoft documents it; whether another
/// organisation's meeting has it, nobody says. The check: `outside chat: yes (… its joinWebUrl …)`.
pub const JOIN_URL: &str = "/onlineMeetingInfo/joinWebUrl";

/// Whether the id of a meeting's conversation is the thread its join link names, as both look to be. To be
/// tried: a meeting whose conversation Quatrelle has. `false`: only [`JOIN_URL`] tells.
pub const THREAD_IS_CHAT: bool = true;
