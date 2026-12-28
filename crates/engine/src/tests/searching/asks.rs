// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the commands an agent must never run without the window asking
//! (`CommandSpec::asks`), whatever "always allow" says. One row per command of the
//! security review's list; the test fails if any of them loses its mark.

use super::*;

mod mailing;
mod unasked;
mod when;

/// Every command that sends, writes, shares, opens, loads or deletes for good, with
/// parameters that make `asks_when` say yes where the mark is conditional.
fn must_ask() -> Vec<(&'static str, Value)> {
    vec![
        // Mail and invitations.
        ("compose.send", json!({})),
        ("mail.delete", json!({"permanent": true})),
        ("mail.deleteRefused", json!({"keys": ["sample:1:1:INBOX"]})),
        ("folder.empty", json!({"folder": "INBOX"})),
        ("rules.delete", json!({"index": 0})),
        ("rules.add", json!({"rule": {"name": "r", "when": {}, "do": {"forwardTo": ["a@b.c"]}}})),
        ("rules.set", json!({"rules": []})),
        ("rules.replaceOutlookCopy", json!({"account": "sample"})),
        ("rules.server.save", json!({"account": "sample", "id": "r", "rule": {}})),
        ("rules.server.enabled", json!({"account": "sample", "id": "r", "enabled": true})),
        ("rules.server.delete", json!({"account": "sample", "id": "r"})),
        // Running rules or quick steps executes their actions (they can forward or delete).
        ("rules.run", json!({})),
        ("rules.server.run", json!({"account": "sample", "id": "r"})),
        ("rules.server.resume", json!({"account": "sample"})),
        ("rules.export", json!({"path": "/tmp/rules.json"})),
        ("rules.import", json!({"path": "/tmp/rules.json"})),
        ("quickStep.run", json!({})),
        ("quickStep.1", json!({})),
        ("quickStep.2", json!({})),
        ("quickStep.3", json!({})),
        ("quickStep.4", json!({})),
        ("quickStep.5", json!({})),
        ("quickStep.6", json!({})),
        ("quickStep.7", json!({})),
        ("quickStep.8", json!({})),
        ("quickStep.9", json!({})),
        // Accounts and passwords.
        ("account.add", json!({"email": "zoe@example.org", "password": "pw"})),
        ("account.update", json!({"account": "sample"})),
        // Every message written afterwards asks for a read receipt.
        ("account.readReceipt", json!({"account": "sample", "on": true})),
        // Turned off, security fixes no longer come by themselves.
        ("options.updateAutomatically", json!({"on": false})),
        ("account.remove", json!({"account": "sample"})),
        ("account.setPassword", json!({"account": "sample", "password": "pw"})),
        ("account.setVacation", json!({"account": "sample", "enabled": true, "text": "away"})),
        ("account.importPst", json!({"path": "/tmp/x.pst"})),
        ("account.exportPst", json!({"account": "sample", "path": "/tmp/x.pst"})),
        // Folders and their contents.
        ("folder.delete", json!({"folder": "Archive"})),
        ("folder.setPermissions", json!({"entries": []})),
        ("folder.findPeople", json!({"text": "ana"})),
        // Who acts for the user (never an agent's, even asked about: `agent_command`).
        ("delegates.open", json!({"account": "sample"})),
        ("delegates.save", json!({"delegates": []})),
        ("delegates.reread", json!({})),
        ("delegates.close", json!({})),
        ("messages.saveAs", json!({"path": "/tmp/m.eml"})),
        ("message.saveAs", json!({"path": "/tmp/m.eml"})),
        ("message.exportPdf", json!({"path": "/tmp/m.pdf"})),
        // Sharing.
        ("calendar.subscribe", json!({"url": "https://example.org/c.ics"})),
        ("calendar.share", json!({"email": "a@b.c", "level": "editor"})),
        ("calendar.invitations", json!({})),
        ("calendar.answerInvitation", json!({"id": "u1", "accept": true})),
        ("contacts.share", json!({"email": "a@b.c", "level": "editor"})),
        // Files: read from disk, written to disk, opened, previewed.
        ("file.open", json!({"path": "/tmp/m.eml"})),
        ("file.add", json!({"path": "/tmp/e.ics"})),
        ("file.addToFolder", json!({"paths": ["/tmp/m.eml"], "folder": "INBOX"})),
        ("message.openAttached", json!({"index": 0})),
        ("attachment.save", json!({"index": 0, "path": "/tmp/a.bin"})),
        ("attachment.saveAll", json!({"dir": "/tmp"})),
        ("attachment.preview", json!({"index": 0})),
        ("compose.attach", json!({"path": "/tmp/f.bin"})),
        ("compose.saveAttachment", json!({"index": 0, "path": "/tmp/a.bin"})),
        ("loose.save", json!({"key": "sample:1:1:INBOX", "path": "/tmp/x.eml"})),
        ("loose.saveAttachment", json!({"key": "sample:1:1:INBOX", "index": 0, "path": "/tmp/a.bin"})),
        ("loose.showPictures", json!({"key": "sample:1:1:INBOX"})),
        ("event.saveFile", json!({"uid": "e1", "index": 0, "path": "/tmp/f.bin"})),
        ("contact.saveFile", json!({"uid": "c1", "index": 0, "path": "/tmp/f.vcf"})),
        // Keys, certificates, encryption.
        ("pgp.create", json!({})),
        ("pgp.extend", json!({"fingerprint": "AB12"})),
        ("pgp.backup", json!({"fingerprint": "AB12", "passphrase": "p", "path": "/tmp/key.asc"})),
        ("pgp.exportPublic", json!({"path": "/tmp/pub.asc"})),
        ("pgp.import", json!({"path": "/tmp/key.asc"})),
        ("pgp.forget", json!({"fingerprint": "AB12"})),
        ("pgp.use", json!({"fingerprint": "AB12"})),
        ("pgp.options", json!({"autocrypt": true})),
        ("pgp.importPublic", json!({"path": "/tmp/pub.asc"})),
        ("pgp.importAttached", json!({"index": 0})),
        ("pgp.confirmPublic", json!({"email": "a@b.c", "fingerprint": "AB12"})),
        ("pgp.forgetPublic", json!({"email": "a@b.c"})),
        ("security.import", json!({"path": "/tmp/c.p12"})),
        ("security.findKeys", json!({"module": "/tmp/pkcs11.so"})),
        ("security.useKey", json!({"index": 0})),
        ("security.forget", json!({})),
        ("security.useOlder", json!({"older": "AB:CD"})),
        ("security.defaults", json!({"sign": true})),
        ("compose.security", json!({"sign": true})),
        ("view.encryptWhenPossible", json!({"on": true})),
        // The security watch's own settings: an agent must not switch them off or re-baseline them.
        ("security.rules.accept", json!({"account": "sample"})),
        ("security.rules.trustedDomains", json!({"domains": ["example.org"]})),
        ("security.watch.rules", json!({"on": false})),
        ("security.watch.fraud", json!({"on": false})),
        // Remote content and trust.
        ("message.showPictures", json!({"always": true})),
        ("view.pictures", json!({"value": "always"})),
        ("view.trustSender", json!({"address": "a@b.c"})),
        ("view.checkRevocation", json!({"on": true})),
        // Teams and Webex: messages out, programs and browsers opened, meetings made online.
        ("teams.signIn", json!({})),
        ("teams.reopenSignIn", json!({})),
        ("teams.send", json!({"chat": "c", "text": "hi"})),
        ("teams.create", json!({"people": ["u"], "text": "hi"})),
        ("teams.call", json!({})),
        ("teams.edit", json!({"chat": "c", "message": "m", "text": "hi"})),
        ("teams.delete", json!({"chat": "c", "message": "m"})),
        ("teams.react", json!({"chat": "c", "message": "m", "emoji": "👍"})),
        ("teams.retry", json!({"seq": 1})),
        ("teams.openFile", json!({"chat": "c", "message": "m", "attachment": "a"})),
        ("teams.openInTeams", json!({})),
        // People outside the organization: written to, let in, given the user's files; and what may be.
        ("teams.newInTeams", json!({"people": ["a@client.example"]})),
        ("teams.accept", json!({"chat": "c"})),
        ("teams.shareInOneDrive", json!({"seq": 1})),
        ("teams.mailInstead", json!({"seq": 1})),
        ("teams.settings", json!({"filesOutside": true})),
        ("event.teamsMeeting", json!({"access": {"meeting": "m", "lobby": "everyone"}})),
        ("calendar.teamsMeetingAccess", json!({"lobby": "everyone"})),
        ("webex.signIn", json!({})),
        ("webex.signOut", json!({})),
        ("webex.createMeeting", json!({"summary": "m"})),
        ("webex.updateMeeting", json!({"id": "m"})),
        ("webex.deleteMeeting", json!({"id": "m"})),
        // Nextcloud and Talk: the account's server, its sign-in, and meetings made, changed or
        // deleted on it.
        ("nextcloud.settings", json!({"account": "sample", "server": "https://cloud.example.org"})),
        ("nextcloud.signIn", json!({"account": "sample"})),
        ("nextcloud.signInPassword", json!({"account": "sample", "login": "a", "password": "p"})),
        ("nextcloud.signOut", json!({"account": "sample"})),
        ("talk.createMeeting", json!({"summary": "m"})),
        ("talk.updateMeeting", json!({"account": "sample", "link": "l"})),
        ("talk.deleteMeeting", json!({"account": "sample", "link": "l"})),
        // An invitation declined is deleted on the server, and the inviting server is told.
        ("talk.decline", json!({"account": "sample", "id": 1})),
        // Where mail goes or what runs, set once and used afterwards without asking: the
        // assistant's server (every message it summarises or checks goes there), the program
        // Teams meetings open in, and the apps Teams and Webex sign in to.
        ("assistant.settings", json!({"url": "https://example.org/v1"})),
        ("view.meetingBrowser", json!({"path": "/tmp/program"})),
        ("teams.settings", json!({"clientId": "c"})),
        ("teams.settings", json!({"tenant": "t"})),
        ("webex.settings", json!({"clientId": "c"})),
        ("webex.settings", json!({"secret": "s"})),
        // A vote is sent to whoever asked at once.
        ("mail.vote", json!({"choice": "Yes"})),
        // Checking an account's settings signs in with the password kept, to the server named.
        ("account.check", json!({"account": "sample", "ews": "https://mail.example.org/EWS/Exchange.asmx"})),
        ("account.check", json!({"email": "zoe@example.org", "password": "pw", "imapHost": "imap.example.org"})),
        // The servers of a domain of the agent's choosing are asked at once.
        ("account.findSignInPage", json!({"email": "zoe@example.org"})),
        // An address of the agent's choosing asked for at once: what it read could go in it.
        ("teams.picture", json!({"kind": "outside", "url": "https://example.org/p.png"})),
        ("account.setSignature", json!({"account": "sample", "signature": "x", "rawHtml": "<p>x<img src=\"https://example.org/p.png\"></p>"})),
        ("account.setSignature", json!({"account": "sample", "signature": "x"})),
        // The named signatures are what every account's messages go out with.
        ("signatures.save", json!({"name": "Work", "signature": "x"})),
        ("signatures.save", json!({"name": "Work", "rawHtml": "<p>x<img src=\"https://example.org/p.png\"></p>"})),
        ("signatures.duplicate", json!({"name": "Work"})),
        ("signatures.remove", json!({"name": "Work"})),
        ("account.signatures", json!({"account": "sample", "newMessages": null})),
        // A file written where the agent says.
        ("event.exportPdf", json!({"path": "/tmp/e.pdf"})),
        ("contact.exportPdf", json!({"path": "/tmp/c.pdf"})),
        ("people.exportPdf", json!({"path": "/tmp/p.pdf"})),
        ("task.exportPdf", json!({"path": "/tmp/t.pdf"})),
        // The organisation's people, by whoever's name begins so.
        ("contacts.directory", json!({"query": "zo"})),
        ("directory.list", json!({})),
        ("directory.card", json!({"address": "ann@contoso.example"})),
        ("directory.download", json!({})),
        ("directory.forget", json!({})),
        ("tasks.exportPdf", json!({"path": "/tmp/t.pdf"})),
        ("calendar.exportPdf", json!({"path": "/tmp/c.pdf"})),
        // A message going out, gone for good before it went.
        ("teams.discard", json!({"seq": 1})),
        // The copy of Teams' conversations, with what only this computer has: favorites, who was accepted.
        ("teams.signOut", json!({"deleteCopy": true})),
        // Mail taken off its server, kept in the Archives account on this computer.
        ("archive.byAge", json!({})),
        // Online: a Teams meeting made at Microsoft.
        ("event.teamsMeeting", json!({"add": {"summary": "m", "start": "2026-12-10T10:00", "account": "sample", "calendar": "c"}})),
        // A protection lowered: a scam warning taken back, the scam check off or elsewhere, the
        // External tag off or other domains taken as the organisation's, links opened with their
        // tracking, where photos were taken sent with them.
        ("scam.notScam", json!({"key": "sample:1:1:INBOX"})),
        ("assistant.scamCheck", json!({"enabled": false})),
        ("assistant.scamCheck", json!({"enabled": true})),
        ("view.externalTag", json!({"on": false})),
        ("view.externalTag", json!({"domains": ["example.org"]})),
        ("view.cleanLinks", json!({"on": false})),
        ("view.photoLocation", json!({"on": true})),
        // A sender made safe: their mail skips Junk and the scam check, and its web pictures load
        // (which tells them). A blocked one let through again.
        ("mail.notJunk", json!({"always": true})),
        // A Microsoft 365 mailbox keeps the rule for the sender's mail to come.
        ("mail.alwaysFocused", json!({})),
        ("mail.alwaysOther", json!({})),
        ("junk.neverBlockSender", json!({})),
        ("junk.neverBlockDomain", json!({})),
        ("junk.edit", json!({"list": "safe", "entry": "a@example.org"})),
        ("junk.edit", json!({"list": "recipients", "entry": "list@example.org"})),
        ("junk.neverBlockList", json!({})),
        // Mail out of the Inbox by itself, or the filter taken away.
        ("junk.level", json!({"level": "lists"})),
        ("junk.level", json!({"level": "none"})),
        ("junk.edit", json!({"list": "blocked", "entry": "a@example.org", "on": false})),
        // A contact's address is known to the sender check, and its mail's web pictures may load.
        ("contact.fromMessage", json!({})),
        ("contact.create", json!({"name": "Zoe", "emails": ["zoe@example.org"]})),
        ("contact.create", json!({"name": "Zoe", "emails": "zoe@example.org"})),
        ("contact.update", json!({"uid": "c1", "emails": ["zoe@example.org"]})),
        // The window's own safety nets: deleting for good without a word, the rule watch's
        // hidden rules no longer read (sender addresses hidden: `asks::when`).
        ("view.confirmDelete", json!({"on": false})),
        ("security.rules.associatedRules", json!({"on": false})),
        // A retention tag can have the server delete the mail later.
        ("mail.retentionPolicy", json!({"tag": "t"})),
        ("mail.retentionPolicy", json!({"tag": null})),
        ("folder.retentionPolicy", json!({"folder": "INBOX", "tag": "t"})),
        // The server keeps the subscriptions, and other programs go by them.
        ("folder.unsubscribe", json!({"folder": "Projects"})),
        ("folder.setSubscriptions", json!({"subscribe": ["Projects"]})),
        ("folder.setSubscriptions", json!({"only": true})),
        // The room every Webex invitation carries afterwards.
        ("calendar.webexRoom", json!({"url": "https://example.webex.com/meet/zoe"})),
        // Gone for good: nothing brings back a contact, a task, a note or a template.
        ("contact.delete", json!({"uid": "c1"})),
        ("task.delete", json!({"uid": "t1"})),
        ("note.delete", json!({"uid": "n1"})),
        ("templates.remove", json!({"title": "t"})),
        // A whole book, list or calendar with all it holds.
        ("book.delete", json!({"account": "sample", "book": "b"})),
        ("taskList.delete", json!({"list": "l"})),
        ("calendar.delete", json!({"account": "sample", "calendar": "c"})),
        // The work time an Exchange mailbox keeps, which colleagues see.
        ("calendar.workHours", json!({"start": "09:00"})),
        ("calendar.workTimeHere", json!({})),
        // Settings gone with nothing to bring them back; a look that vouches for a sender; who
        // sent it, no longer in the list.
        ("view.giveColumns", json!({"to": "all"})),
        ("view.giveColumns", json!({"to": "within"})),
        ("view.formatting", json!({"rules": []})),
        ("view.formatting", json!({"unread": false})),
        ("view.formatting", json!({"expired": true})),
        ("view.column", json!({"name": "from", "on": false})),
        ("view.column", json!({"name": "from"})),
        // Whether the files attached are read and kept as text here: the user's to say.
        ("search.files", json!({"on": true})),
        ("search.files", json!({"on": false})),
    ]
}

/// Commands marked `asks_when`, with params that make it say no: the mark doesn't ask about
/// what reaches nowhere (the window would ask about everything, and be clicked through).
fn must_not_ask() -> Vec<(&'static str, Value)> {
    vec![
        ("mail.delete", json!({})),
        ("mail.archive", json!({})),
        ("teams.picture", json!({"kind": "photo", "user": "u"})),
        ("event.teamsMeeting", json!({"remove": {"id": "m"}})),
        ("teams.signOut", json!({})),
        ("teams.signOut", json!({"deleteCopy": false})),
        ("view.externalTag", json!({"on": true})),
        ("view.formatting", json!({})),
        ("view.column", json!({"name": "from", "on": true})),
        ("view.column", json!({"name": "size"})),
        ("view.cleanLinks", json!({"on": true})),
        ("view.photoLocation", json!({"on": false})),
        ("view.confirmDelete", json!({"on": true})),
        ("security.rules.associatedRules", json!({"on": true})),
        ("mail.notJunk", json!({})),
        ("junk.edit", json!({"list": "blocked", "entry": "a@example.org"})),
        ("junk.edit", json!({"list": "safe", "entry": "a@example.org", "on": false})),
        ("junk.edit", json!({"list": "recipients", "entry": "list@example.org", "on": false})),
        ("contact.create", json!({"name": "Zoe"})),
        ("contact.update", json!({"uid": "c1", "title": "Editor"})),
        ("compose.close", json!({})),
        ("compose.discard", json!({})),
        ("options.updateAutomatically", json!({"on": true})),
        ("search.files", json!({})),
    ]
}

/// Reads an agent may do without asking: listing keys, certificates, known people.
const READS: &[&str] =
    &["pgp.keys", "pgp.known", "security.certificates", "view.readingOptions", "rules.list", "security.rules.audit", "security.rules.journal"];

#[test]
fn every_command_that_may_leave_the_mailbox_asks_the_window() {
    let s = sample_session("asks-must-ask");
    let registry = s.registry();
    // Every one that doesn't, said at once.
    let mut wrong = Vec::new();
    for (id, params) in must_ask() {
        match registry.get(id).map(|spec| spec.asks) {
            None => wrong.push(format!("no such command: {id}")),
            Some(None) => wrong.push(format!("{id} lost its `asks` mark: an agent could run it with always-allow")),
            Some(Some(asks)) if !asks(&s, &params) => wrong.push(format!("{id} with {params} must ask the window")),
            Some(Some(_)) => {}
        }
    }
    for (id, params) in must_not_ask() {
        match registry.get(id).map(|spec| spec.asks) {
            None => wrong.push(format!("no such command: {id}")),
            Some(None) => wrong.push(format!("{id} isn't marked `asks_when`")),
            Some(Some(asks)) if asks(&s, &params) => {
                wrong.push(format!("{id} with {params} asks, as things are, about nothing that leaves the mailbox"))
            }
            Some(Some(_)) => {}
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    done(s);
}

#[test]
fn reads_an_agent_does_without_asking_are_not_marked() {
    let s = sample_session("asks-reads");
    let registry = s.registry();
    for id in READS {
        let spec = registry.get(id).unwrap_or_else(|| panic!("no such command: {id}"));
        assert!(spec.asks.is_none(), "{id} is a read and must not be marked");
    }
    done(s);
}

/// Every command is either marked `asks` where it's written, or named in
/// [`unasked::UNASKED`] with why it runs unasked: a new command with neither fails here (the
/// marks were set by hand, and the list had holes), and none is both.
#[test]
fn every_command_is_marked_or_said_to_run_unasked() {
    let s = sample_session("asks-registry");
    let registry = s.registry();
    let mut named = std::collections::HashSet::new();
    for (why, ids) in unasked::UNASKED {
        assert!(!why.trim().is_empty(), "a family of UNASKED says why");
        for id in *ids {
            assert!(named.insert(*id), "{id} is named twice in UNASKED");
            let spec = registry.get(id).unwrap_or_else(|| panic!("UNASKED names {id}, which isn't a command"));
            assert!(spec.asks.is_none(), "{id} is marked `asks` and named in UNASKED: take it out of one");
        }
    }
    let unclassified: Vec<&str> = registry.all().iter().filter(|c| c.asks.is_none() && !named.contains(c.id)).map(|c| c.id).collect();
    assert!(unclassified.is_empty(), "mark these `asks` where they're written, or name them in UNASKED with why they run unasked: {unclassified:?}");
    for id in READS {
        assert!(named.contains(id), "{id} is a read: named in UNASKED");
    }
    done(s);
}

/// A command that takes a link off the user's Nextcloud runs unasked only in a family whose why
/// says so: never among those that only move about the window.
#[test]
fn unasked_commands_that_take_a_link_off_say_so() {
    for id in ["compose.removeLink", "compose.linkToCopy"] {
        let (why, _) = unasked::UNASKED.iter().find(|(_, ids)| ids.contains(&id)).unwrap_or_else(|| panic!("{id} in UNASKED"));
        assert!(why.contains("Nextcloud"), "{id}: {why}");
    }
}
