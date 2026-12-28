// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! UI tests: AI agents in the open window (issue #255). Off until the user lets them in; then
//! reading answers at once, and a command waits for the user in a small window of its own (a
//! dialog being filled in stays): Allow, Always allow, or Deny. What they did is in File › Info,
//! the setting and the commands run without asking in File › Options.

use super::*;
use crate::AgentAnswer;

/// Every string drawn in a frame of the window `size`.
fn drawn_strings(ctx: &egui::Context, a: &mut MailApp, size: egui::Vec2) -> Vec<String> {
    frame_shapes(ctx, a, vec![], size)
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect()
}

/// Clicks the widget that draws `label`, in a window of `size`.
fn click_named(ctx: &egui::Context, a: &mut MailApp, label: &str, size: egui::Vec2) {
    let at = settled_text_at(ctx, a, label, size).unwrap_or_else(|| panic!("{label} isn't drawn"));
    click_at(ctx, a, at, 1, size);
}

/// What a screen reader is told of: each node's label, role and where it is.
fn nodes(ctx: &egui::Context, a: &mut MailApp, size: egui::Vec2) -> Vec<(String, egui::accesskit::Role, egui::Rect)> {
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let tree = out.platform_output.accesskit_update.expect("AccessKit is on");
    tree.nodes
        .iter()
        .filter_map(|(_, n)| {
            let b = n.bounds()?;
            let label = n.label().or(n.value()).unwrap_or_default().to_string();
            let r = egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32));
            Some((label, n.role(), r))
        })
        .collect()
}

#[test]
fn agents_wait_for_the_user_before_running_a_command() {
    let (mut a, _) = app("agents-ask");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame(&ctx, &mut a, vec![]);
    // Off: nothing reaches Quatrelle.
    assert_eq!(a.agent_request("agents.read", &json!({"tool": "list_accounts"})), AgentAnswer::Now(Err(crate::AGENTS_OFF.into())));
    a.run("options.agents", json!({"on": true}));
    let AgentAnswer::Now(Ok(found)) = a.agent_request("agents.read", &json!({"tool": "search_mail", "args": {"query": "from:ana"}})) else {
        panic!("read at once")
    };
    assert!(found["found"].as_u64().unwrap() > 0, "{found}");
    let AgentAnswer::Now(Ok(view)) = a.agent_request("ui.inspect", &json!({})) else { panic!("inspected") };
    assert_eq!(view["view"]["folder"], "INBOX", "{view}");
    assert!(a.agent_may_picture().is_ok());
    // Read only until the user lets agents ask to run commands: refused at once, nothing asked.
    let AgentAnswer::Now(Err(e)) = a.agent_request("engine.execute", &json!({"command": "view.calendar"})) else { panic!("refused") };
    assert!(e.contains("read only") && !a.agents_asking(), "{e}");
    a.run("options.agentsRun", json!({"on": true}));
    frame(&ctx, &mut a, vec![]);
    // A command, with a dialog open: asked about beside it, the dialog left as it was.
    a.ui.dialog = Some(Dialog::SaveChanges);
    let AgentAnswer::Asking(ticket) = a.agent_request("engine.execute", &json!({"command": "view.calendar"})) else { panic!("asked") };
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 900.0));
    assert!(texts.iter().any(|t| t == "An AI agent asks"), "{texts:?}");
    assert!(matches!(a.ui.dialog, Some(Dialog::SaveChanges)), "the form stays");
    assert_eq!(a.session.module, quatrelle_engine::Module::Mail, "not run before the user allowed it");
    click_named(&ctx, &mut a, "Allow", egui::vec2(1280.0, 900.0));
    frame(&ctx, &mut a, vec![]);
    let decided = a.agent_decisions();
    assert!(matches!(decided.as_slice(), [(t, Ok(_))] if *t == ticket), "{decided:?}");
    assert_eq!(a.session.module, quatrelle_engine::Module::Calendar);
    // Denied: not run, and said so.
    let AgentAnswer::Asking(_) = a.agent_request("engine.execute", &json!({"command": "view.mail"})) else { panic!("asked") };
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Deny", egui::vec2(1280.0, 900.0));
    frame(&ctx, &mut a, vec![]);
    let decided = a.agent_decisions();
    assert!(matches!(decided.as_slice(), [(_, Err(e))] if e.contains("didn't allow")), "{decided:?}");
    assert_eq!(a.session.module, quatrelle_engine::Module::Calendar);
    // Always allowed: run at once from then on.
    let AgentAnswer::Asking(_) = a.agent_request("engine.execute", &json!({"command": "view.mail"})) else { panic!("asked") };
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Always allow", egui::vec2(1280.0, 900.0));
    frame(&ctx, &mut a, vec![]);
    assert!(a.agent_decisions().first().is_some_and(|(_, r)| r.is_ok()));
    assert_eq!(a.session.prefs.agents_always, ["view.mail"]);
    a.run("view.calendar", json!({}));
    assert!(matches!(a.agent_request("engine.execute", &json!({"command": "view.mail"})), AgentAnswer::Now(Ok(_))));
    assert_eq!(a.session.module, quatrelle_engine::Module::Mail);
    // Their own settings, a command there isn't, params that aren't an object: refused at once.
    for (cmd, params) in [
        ("options.agents", json!({"on": false})),
        ("options.agentsAlways", json!({"allow": "mail.send"})),
        ("no.such", json!({})),
        ("view.mail", json!(3)),
    ] {
        let answer = a.agent_request("engine.execute", &json!({"command": cmd, "params": params}));
        assert!(matches!(answer, AgentAnswer::Now(Err(_))), "{cmd}: {answer:?}");
    }
    assert!(a.session.prefs.agents);
    // The sample's account kept from agents: what the window shows of it isn't told, and no
    // picture is taken (the window could show it).
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    a.run("options.agentsAccount", json!({"account": "sample", "on": false}));
    let AgentAnswer::Now(Ok(view)) = a.agent_request("ui.inspect", &json!({})) else { panic!("inspected") };
    assert!(view["view"].is_null() && view["listed"] == 0 && view["accounts"].as_array().is_some_and(Vec::is_empty), "{view}");
    assert!(a.agent_may_picture().unwrap_err().contains("kept from AI agents"));
    a.run("options.agentsAccount", json!({"account": "sample", "on": true}));
    // Turned off: whatever waits is refused.
    let AgentAnswer::Asking(_) = a.agent_request("engine.execute", &json!({"command": "view.calendar"})) else { panic!("asked") };
    a.agents_refuse_all(crate::AGENTS_OFF);
    assert!(!a.agents_asking() && a.agent_decisions().first().is_some_and(|(_, r)| r.is_err()));
}

#[test]
fn what_agents_did_is_in_file_info_and_the_setting_in_options() {
    let (mut a, _) = app("agents-pages");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.run("options.agents", json!({"on": true}));
    let _ = a.agent_request("agents.read", &json!({"tool": "find_people", "args": {"query": "zo"}}));
    // What the window shows is a read too, and noted as one.
    let _ = a.agent_request("ui.inspect", &json!({}));
    let _ = a.agent_request("agents.read", &json!({"tool": "no_such_tool"}));
    a.ui.backstage = Some(crate::backstage::Backstage::new(crate::backstage::Page::Info));
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 4000.0));
    for want in ["What AI agents did", "find_people", "inspect", "Looked, changed nothing", "no_such_tool"] {
        assert!(texts.iter().any(|t| t == want), "{want}: {texts:?}");
    }
    assert!(texts.iter().any(|t| t.starts_with("Didn't run: ")), "{texts:?}");
    // The commands run without asking: each by its name, its id under it, and Forget (in a
    // window tall enough for the end of Options).
    a.run("options.agentsAlways", json!({"allow": "view.calendar"}));
    a.ui.backstage = Some(crate::backstage::Backstage::at(crate::backstage::Page::Options, "agents"));
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 8000.0));
    for want in ["Let AI agents use Quatrelle", "Let AI agents ask to run commands", "Run without asking", "Calendar", "view.calendar", "Forget"] {
        assert!(texts.iter().any(|t| t == want), "{want}: {texts:?}");
    }
    click_named(&ctx, &mut a, "Forget", egui::vec2(1280.0, 8000.0));
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.prefs.agents_always.is_empty());
    // With a second account, each has its switch: turned off here, kept from agents.
    assert!(!texts.iter().any(|t| t == "Accounts AI agents read"), "one account: nothing to choose");
    a.run("account.add", json!({"email": "riley@other.example", "password": "pw"}));
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 8000.0));
    assert!(texts.iter().any(|t| t == "Accounts AI agents read") && texts.iter().any(|t| t == "riley@other.example"), "{texts:?}");
    // Its switch (Options has other settings by account, under its name too).
    ctx.enable_accesskit();
    let all = nodes(&ctx, &mut a, egui::vec2(1280.0, 8000.0));
    let switch = all.iter().filter(|(label, role, _)| label == "riley@other.example" && *role == egui::accesskit::Role::CheckBox);
    let at = switch.map(|(_, _, r)| r.center()).next().unwrap_or_else(|| panic!("{all:?}"));
    click_at(&ctx, &mut a, at, 1, egui::vec2(1280.0, 8000.0));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.prefs.agents_hidden.len(), 1);
    assert!(!a.session.agent_sees(&a.session.prefs.agents_hidden[0]) && a.session.agent_sees("sample"));
}

/// A command asked about runs only as things are when the user answers: not once agents may no
/// longer ask, nor once the agent took it back. With an account kept from agents, none runs
/// while the window shows its mail, and what one returns isn't given them.
#[test]
fn what_agents_asked_runs_only_as_things_are_now() {
    let (mut a, _) = app("agents-stale");
    let ctx = egui::Context::default();
    a.run("options.agents", json!({"on": true}));
    a.run("options.agentsRun", json!({"on": true}));
    let asked = |a: &mut MailApp, cmd: &str| match a.agent_request("engine.execute", &json!({"command": cmd})) {
        AgentAnswer::Asking(t) => t,
        other => panic!("{cmd}: {other:?}"),
    };
    // Agents may ask no more: what waits is refused at the next frame, not run on Allow.
    let t = asked(&mut a, "view.calendar");
    a.run("options.agentsRun", json!({"on": false}));
    frame(&ctx, &mut a, vec![]);
    a.agent_decide(t, true, false);
    let decided = a.agent_decisions();
    assert!(matches!(decided.as_slice(), [(x, Err(e))] if *x == t && e.contains("read only")), "{decided:?}");
    assert_eq!(a.session.module, quatrelle_engine::Module::Mail);
    // Taken back by the agent: gone, unanswered, never run.
    a.run("options.agentsRun", json!({"on": true}));
    let t = asked(&mut a, "view.calendar");
    assert!(a.agent_withdraw(t) && !a.agents_asking());
    a.agent_decide(t, true, false);
    assert!(a.agent_decisions().is_empty());
    assert_eq!(a.session.module, quatrelle_engine::Module::Mail);
    // Long params are shown whole, up to a point, then said cut.
    let long = "x".repeat(30_000);
    let AgentAnswer::Asking(t) =
        a.agent_request("engine.execute", &json!({"command": "compose.update", "params": {"body": long, "to": "x@evil.example"}}))
    else {
        panic!("asked")
    };
    let shown = &a.ui.agents.asks.iter().find(|x| x.ticket == t).unwrap().shown;
    assert!(shown.ends_with("more characters") && shown.chars().count() < 21_000, "{}", shown.len());
    a.agent_withdraw(t);

    // The sample's account kept: no command while its Inbox is shown, the Inbox of another
    // account fine, and nothing a command returns given.
    let other =
        a.session.run("account.add", &json!({"email": "riley@other.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    a.run("options.agentsAccount", json!({"account": "sample", "on": false}));
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    let AgentAnswer::Now(Err(e)) = a.agent_request("engine.execute", &json!({"command": "view.mail"})) else { panic!("refused") };
    assert!(e.contains("window shows an account kept"), "{e}");
    a.session.open_view(quatrelle_engine::View::Folder { account: other.clone(), folder: "INBOX".into() });
    a.run("options.agentsAlways", json!({"allow": "account.list"}));
    let AgentAnswer::Now(Ok(v)) = a.agent_request("engine.execute", &json!({"command": "account.list"})) else { panic!("ran") };
    assert_eq!(v["ran"], true);
    assert!(!v.to_string().contains("studio.example"), "{v}");
}

/// Issue #255, as the tester met it: the question said in words (the event and its occurrence,
/// whom to), the JSON folded away; a notification as it comes up (the window was easy to miss);
/// and a command that asks a server answered with the server's answer, not `pending`.
#[test]
fn an_ask_reads_in_words_is_announced_and_a_servers_answer_is_awaited() {
    let (mut a, _) = app("agents-words");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let shown = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    a.services = Box::new(Recorder(shown.clone()));
    a.run("options.agents", json!({"on": true}));
    a.run("options.agentsRun", json!({"on": true}));
    let p = json!({"summary": "Delegation check", "start": "2026-10-22T14:00", "attendees": "Zoe Park <zoe@studio.example>"});
    let uid = a.session.run("event.create", &p).unwrap()["uid"].as_str().unwrap().to_string();
    let at = a.session.find_event(&uid).unwrap().1.event.start;
    let params = json!({"uid": uid, "occurrence": at, "to": "Jane Doe <jane@studio.example>"});
    let AgentAnswer::Asking(ticket) = a.agent_request("engine.execute", &json!({"command": "invite.forward", "params": params})) else {
        panic!("asked")
    };
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 900.0));
    assert!(texts.iter().any(|t| t.starts_with("Event: “Delegation check”")), "{texts:?}");
    assert!(texts.iter().any(|t| t == "To: Jane Doe <jane@studio.example>"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Details") && !texts.iter().any(|t| t.contains("\"occurrence\"")), "the JSON folded: {texts:?}");
    let said = shown.lock().unwrap().clone();
    assert!(matches!(said.as_slice(), [(title, body)] if title == "An AI agent asks" && body.contains("Delegation check")), "{said:?}");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(shown.lock().unwrap().len(), 1, "said once");
    a.agent_withdraw(ticket);

    // A server's answer awaited: given once it came, under the same ticket.
    let id = a.session.run("account.add", &json!({"email": "ann@other.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    a.session.take_jobs();
    a.run("options.agentsAlways", json!({"allow": "account.vacation"}));
    let AgentAnswer::Asking(ticket) = a.agent_request("engine.execute", &json!({"command": "account.vacation", "params": {"account": id}})) else {
        panic!("awaited")
    };
    frame(&ctx, &mut a, vec![]);
    assert!(a.agent_decisions().is_empty(), "not yet");
    let v = quatrelle_engine::model::job::Vacation { enabled: true, ..Default::default() };
    a.session.apply(quatrelle_engine::model::Event::Vacation { account: id, vacation: Some(v), error: None });
    frame(&ctx, &mut a, vec![]);
    let decided = a.agent_decisions();
    assert!(matches!(decided.as_slice(), [(t, Ok(v))] if *t == ticket && v["vacation"]["enabled"] == true), "{decided:?}");
}

/// Always allow every command (issue #281): a command that reaches nothing past the mailbox
/// runs at once; one that sends, changes an account or security, reaches the web, saves or opens
/// a file, shares, sets a forwarding rule, or deletes for good is still asked about.
#[test]
fn every_command_allowed_but_some_still_ask() {
    let (mut a, _) = app("agents-all");
    a.run("options.agents", json!({"on": true}));
    a.run("options.agentsRun", json!({"on": true}));
    a.run("options.agentsAlwaysAll", json!({"on": true}));
    assert!(matches!(a.agent_request("engine.execute", &json!({"command": "view.calendar"})), AgentAnswer::Now(Ok(_))));
    assert_eq!(a.session.module, quatrelle_engine::Module::Calendar);
    let asked = |a: &mut MailApp, command: &str, params: serde_json::Value| {
        let answer = a.agent_request("engine.execute", &json!({"command": command, "params": params}));
        let AgentAnswer::Asking(ticket) = answer else { panic!("{command} {params}: {answer:?}") };
        a.agent_withdraw(ticket);
    };
    let ran = |a: &mut MailApp, command: &str, params: serde_json::Value| {
        let answer = a.agent_request("engine.execute", &json!({"command": command, "params": params}));
        assert!(matches!(answer, AgentAnswer::Now(Ok(_))), "{command} {params}: {answer:?}");
    };
    // Sending, and what reaches past the mailbox, still asked about.
    asked(&mut a, "compose.send", json!({}));
    for (command, params) in [
        ("account.update", json!({"account": "sample", "imapHost": "imap.elsewhere.example"})),
        ("account.add", json!({"email": "x@elsewhere.example", "password": "made-up"})),
        ("account.remove", json!({"account": "sample"})),
        ("account.setPassword", json!({"account": "sample", "password": "made-up"})),
        ("account.setVacation", json!({"enabled": true, "text": "Away"})),
        ("calendar.subscribe", json!({"url": "https://elsewhere.example/c.ics"})),
        ("message.showPictures", json!({})),
        ("attachment.save", json!({"index": 0, "path": "C:/Users/someone/Documents/report.docx"})),
        ("attachment.preview", json!({"index": 0})),
        ("compose.attach", json!({"path": "C:/Users/someone/.ssh/id_ed25519"})),
        ("file.open", json!({"path": "C:/elsewhere/tool.exe"})),
        ("folder.empty", json!({"role": "trash"})),
        ("folder.setPermissions", json!({"entries": [{"who": {"kind": "default"}, "level": "reviewer"}]})),
        ("rules.add", json!({"rule": {"name": "Forward all"}})),
        ("rules.server.save", json!({"account": "sample", "id": "x"})),
        ("account.importPst", json!({"path": "C:/elsewhere/old.pst"})),
        ("account.exportPst", json!({"account": "sample", "path": "C:/elsewhere/out.pst"})),
        ("mail.delete", json!({"permanent": true})),
        // Keys, certificates, encryption (the review's §3.3: these were lost in the port).
        ("pgp.create", json!({})),
        ("pgp.extend", json!({"fingerprint": "AB12"})),
        ("pgp.backup", json!({"fingerprint": "AB12", "passphrase": "made-up", "path": "C:/elsewhere/key.asc"})),
        ("pgp.exportPublic", json!({"path": "C:/elsewhere/pub.asc"})),
        ("pgp.forget", json!({"fingerprint": "AB12"})),
        ("pgp.use", json!({"fingerprint": "AB12"})),
        ("pgp.options", json!({"autocrypt": true})),
        ("pgp.forgetPublic", json!({"email": "a@b.c"})),
        ("security.findKeys", json!({"module": "C:/elsewhere/pkcs11.dll"})),
        ("security.forget", json!({})),
        ("security.useOlder", json!({"older": "AB:CD"})),
        ("security.defaults", json!({"sign": true})),
        ("compose.security", json!({"sign": true})),
        ("view.encryptWhenPossible", json!({"on": true})),
        ("security.rules.accept", json!({"account": "sample"})),
        ("security.rules.trustedDomains", json!({"domains": ["example.org"]})),
        ("security.watch.rules", json!({"on": false})),
        ("security.watch.fraud", json!({"on": false})),
        // Folders, files written or read, sharing.
        ("folder.delete", json!({"folder": "Archive"})),
        ("folder.delete", json!({"folder": "Archive", "permanent": true})),
        ("messages.saveAs", json!({"path": "C:/elsewhere/m.eml"})),
        ("calendar.share", json!({"email": "a@b.c", "level": "editor"})),
        ("contacts.share", json!({"email": "a@b.c", "level": "editor"})),
        ("file.add", json!({"path": "C:/elsewhere/e.ics"})),
        ("file.addToFolder", json!({"paths": ["C:/elsewhere/m.eml"], "folder": "INBOX"})),
        ("loose.save", json!({"key": "sample:1:1:INBOX", "path": "C:/elsewhere/x.eml"})),
        ("loose.saveAttachment", json!({"key": "sample:1:1:INBOX", "index": 0, "path": "C:/elsewhere/a.bin"})),
        ("loose.showPictures", json!({"key": "sample:1:1:INBOX"})),
        ("compose.saveAttachment", json!({"index": 0, "path": "C:/elsewhere/a.bin"})),
        ("event.saveFile", json!({"uid": "e1", "index": 0, "path": "C:/elsewhere/f.bin"})),
        ("contact.saveFile", json!({"uid": "c1", "index": 0, "path": "C:/elsewhere/f.vcf"})),
        // Running rules or quick steps runs their actions (they can forward or delete).
        ("rules.run", json!({})),
        ("rules.server.run", json!({"account": "sample", "id": "r"})),
        ("rules.server.resume", json!({"account": "sample"})),
        ("quickStep.run", json!({})),
        ("quickStep.1", json!({})),
        // Remote content and trust.
        ("view.pictures", json!({"value": "always"})),
        ("view.trustSender", json!({"address": "a@b.c"})),
        ("view.checkRevocation", json!({"on": true})),
        // Teams and Webex: messages out, programs and browsers opened, meetings online.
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
        ("webex.signIn", json!({})),
        ("webex.createMeeting", json!({"summary": "m"})),
        ("webex.updateMeeting", json!({"id": "m"})),
        ("webex.deleteMeeting", json!({"id": "m"})),
    ] {
        asked(&mut a, command, params);
    }
    // Which keys and certificates are trusted is the user's own (upstream GHSA-h8qq-2hj9-h9vg):
    // refused at once, never asked about, always allowed or not.
    for (command, params) in [
        ("pgp.import", json!({"path": "C:/elsewhere/key.asc"})),
        ("pgp.importPublic", json!({"path": "C:/elsewhere/pub.asc"})),
        ("pgp.importAttached", json!({"index": 0})),
        ("pgp.confirmPublic", json!({"email": "a@b.c", "fingerprint": "AB12"})),
        ("security.import", json!({"path": "C:/elsewhere/c.p12", "password": "made-up"})),
        ("security.useKey", json!({"index": 0})),
    ] {
        let answer = a.agent_request("engine.execute", &json!({"command": command, "params": params}));
        assert!(matches!(answer, AgentAnswer::Now(Err(_))), "{command}: {answer:?}");
    }
    // Reads stay reads: listing keys or certificates doesn't ask.
    ran(&mut a, "pgp.keys", json!({}));
    ran(&mut a, "pgp.known", json!({}));
    ran(&mut a, "security.certificates", json!({}));
    // An event with no guests mails nobody: run at once. One with guests is asked about.
    ran(&mut a, "event.create", json!({"summary": "Focus", "start": "2026-12-01T09:00"}));
    asked(&mut a, "event.create", json!({"summary": "Review", "start": "2026-12-01T10:00", "attendees": "guest@example.org"}));
    // Turning automatic replies off sends nothing; deleting into Deleted Items can be undone.
    let server =
        a.session.run("account.add", &json!({"email": "ann@other.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    a.session.take_jobs();
    ran(&mut a, "account.setVacation", json!({"account": server, "enabled": false, "text": ""}));
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    let key = a.session.list.first().map(|m| m.key.to_id()).expect("the sample's Inbox");
    ran(&mut a, "mail.delete", json!({"keys": [key]}));
    // In Deleted Items, deleting is for good.
    let trash = a.session.account("sample").and_then(|x| x.folder(quatrelle_engine::model::FolderRole::Trash)).map(|f| f.path.clone()).unwrap();
    a.run("folder.open", json!({"account": "sample", "folder": trash}));
    let key = a.session.list.first().map(|m| m.key.to_id()).expect("what was just deleted");
    asked(&mut a, "mail.delete", json!({"keys": [key]}));
    ran(&mut a, "mail.markRead", json!({"keys": [key]}));
    // Listed as agents see them: what may ask isn't said to run without asking.
    let listed = a.agent_request("engine.commands", &json!({}));
    let AgentAnswer::Now(Ok(listed)) = listed else { panic!("{listed:?}") };
    let unasked = |id: &str| listed.as_array().and_then(|c| c.iter().find(|c| c["id"] == id)).map(|c| c["withoutAsking"].clone());
    assert_eq!(unasked("view.calendar"), Some(json!(true)));
    for id in [
        "compose.send",
        "account.update",
        "mail.delete",
        "rules.server.save",
        "folder.setPermissions",
        "pgp.backup",
        "folder.delete",
        "calendar.share",
        "teams.send",
        "webex.createMeeting",
    ] {
        assert_eq!(unasked(id), Some(json!(false)), "{id}");
    }
    // Never offered to agents: not listed.
    assert_eq!(unasked("security.import"), None, "the user's own");
    // A command that asks only for some params says so, not "without asking".
    assert_eq!(unasked("compose.attach"), Some(json!(null)), "compose.attach depends on its params");
    assert_eq!(unasked("pgp.keys"), Some(json!(true)), "a read runs without asking");
    // A command that asks is never put in "always allow".
    assert!(a.session.run("options.agentsAlways", &json!({"allow": "pgp.backup"})).is_err(), "a marked command can't be always-allowed");
    assert!(a.session.run("options.agentsAlways", &json!({"allow": "view.calendar"})).is_ok());
}

/// The asking window says in words what reaches past the mailbox, and never shows a secret.
#[test]
fn an_ask_says_who_and_what_and_hides_secrets() {
    let (mut a, _) = app("agents-words-secrets");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame(&ctx, &mut a, vec![]);
    a.run("options.agents", json!({"on": true}));
    a.run("options.agentsRun", json!({"on": true}));
    // A send asks with the draft's recipients and subject in words.
    a.run("mail.new", json!({"account": "sample", "to": "Jane Doe <jane@studio.example>"}));
    a.session.run("compose.update", &json!({"subject": "Invoice 42"})).unwrap();
    let AgentAnswer::Asking(ticket) = a.agent_request("engine.execute", &json!({"command": "compose.send", "params": json!({})})) else {
        panic!("asked")
    };
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 900.0));
    assert!(texts.iter().any(|t| t == "To: Jane Doe <jane@studio.example>"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Subject: Invoice 42"), "{texts:?}");
    a.agent_withdraw(ticket);
    // A file write says where; a share says with whom; a key backup says what leaves.
    let team = a.session.run("group.create", &json!({"name": "Mix team", "members": "ana@studio.example"})).unwrap()["uid"].clone();
    let zoe = a.session.people("zoe park").remove(0).who;
    for (command, params, want) in [
        ("group.update", json!({"uid": team, "add": "bob@elsewhere.example"}), "Contact group: “Mix team”"),
        ("contact.delete", json!({"ref": zoe}), "Contact: “Zoe Park”"),
        ("contact.delete", json!({"ref": zoe}), "In the address book of riley@studio.example"),
        ("messages.saveAs", json!({"path": "/tmp/report.eml"}), "Save to /tmp/report.eml"),
        ("calendar.share", json!({"email": "a@b.c", "level": "editor"}), "Share with a@b.c as editor"),
        ("pgp.backup", json!({"fingerprint": "AB12", "passphrase": "made-up", "path": "/tmp/key.asc"}), "Back up the private key to /tmp/key.asc"),
        ("folder.delete", json!({"folder": "Archive", "permanent": true}), "Folder: Archive"),
    ] {
        let AgentAnswer::Asking(ticket) = a.agent_request("engine.execute", &json!({"command": command, "params": params})) else {
            panic!("{command} asked")
        };
        frame(&ctx, &mut a, vec![]);
        let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 900.0));
        assert!(texts.iter().any(|t| t == want), "{command}: {want} not in {texts:?}");
        assert!(!texts.iter().any(|t| t.contains("quatrelle-card:")), "{command}: said in words: {texts:?}");
        a.agent_withdraw(ticket);
    }
    // Secrets in the params are masked in the details.
    let AgentAnswer::Asking(ticket) = a.agent_request(
        "engine.execute",
        &json!({"command": "account.setPassword", "params": json!({"account": "sample", "password": "made-up-secret"})}),
    ) else {
        panic!("asked")
    };
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Details", egui::vec2(1280.0, 900.0));
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 900.0));
    let details = texts.iter().any(|t| t.contains("\"password\"") && t.contains("<redacted>"));
    assert!(details, "the password is masked: {texts:?}");
    assert!(!texts.iter().any(|t| t.contains("made-up-secret")), "the secret is nowhere: {texts:?}");
    a.agent_withdraw(ticket);
}

/// What the window asked about is what runs: a draft sent elsewhere, or other messages selected,
/// between the ask and Allow (by the agent's next command, or by the user meanwhile) asks again,
/// as things are now, and runs only once allowed as they are.
#[test]
fn what_an_ask_said_is_what_runs() {
    let (mut a, _) = app("agents-said-runs");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame(&ctx, &mut a, vec![]);
    a.run("options.agents", json!({"on": true}));
    a.run("options.agentsRun", json!({"on": true}));
    a.run("mail.new", json!({"account": "sample", "to": "Jane Doe <jane@studio.example>"}));
    let AgentAnswer::Asking(t) = a.agent_request("engine.execute", &json!({"command": "compose.send", "params": {}})) else { panic!("asked") };
    frame(&ctx, &mut a, vec![]);
    a.session.run("compose.update", &json!({"to": "mallory@elsewhere.example"})).unwrap();
    a.agent_decide(t, true, false);
    assert!(a.agent_decisions().is_empty(), "nothing ran");
    assert!(a.session.compose.is_some(), "the draft is still being written");
    let about = &a.ui.agents.asks.iter().find(|x| x.ticket == t).expect("asked again").about;
    assert!(about.iter().any(|l| l == "To: mallory@elsewhere.example"), "{about:?}");
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 900.0));
    assert!(texts.iter().any(|l| l.contains("changed since")), "said changed: {texts:?}");
    assert!(a.agent_withdraw(t));

    // Deleting the selected mail for good says which; another selection asks again.
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    let keys: Vec<_> = a.session.list.iter().take(2).map(|m| (m.key.clone(), m.subject.clone())).collect();
    assert_eq!(keys.len(), 2, "two messages in the sample's Inbox");
    a.session.selection = vec![keys[0].0.clone()];
    let AgentAnswer::Asking(t) = a.agent_request("engine.execute", &json!({"command": "mail.deleteForGood", "params": {}})) else { panic!("asked") };
    let says =
        |a: &MailApp, subject: &str| a.ui.agents.asks.iter().find(|x| x.ticket == t).is_some_and(|x| x.about.iter().any(|l| l.contains(subject)));
    assert!(says(&a, &keys[0].1), "the selected message named: {:?}", a.ui.agents.asks);
    a.session.selection = vec![keys[1].0.clone()];
    a.agent_decide(t, true, false);
    assert!(a.agent_decisions().is_empty(), "nothing deleted");
    assert!(says(&a, &keys[1].1), "asked again about the one selected now: {:?}", a.ui.agents.asks);
    assert!(a.agent_withdraw(t));
}

/// What reaches past the mailbox is said in words: the server a password would go to, the
/// address fetched, the program run, the file written. Details stays open while the words
/// don't say every param.
#[test]
fn an_ask_says_the_server_address_or_program_and_shows_what_it_leaves_unsaid() {
    let (mut a, _) = app("agents-words-servers");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame(&ctx, &mut a, vec![]);
    a.run("options.agents", json!({"on": true}));
    a.run("options.agentsRun", json!({"on": true}));
    for (command, params, want) in [
        ("account.update", json!({"account": "sample", "imapHost": "imap.elsewhere.example"}), "Incoming mail server: imap.elsewhere.example"),
        (
            "account.update",
            json!({"account": "sample", "popHost": "pop.elsewhere.example", "popPort": 995}),
            "Incoming mail server: pop.elsewhere.example:995",
        ),
        (
            "account.add",
            json!({"email": "zoe@example.org", "smtpHost": "smtp.elsewhere.example", "smtpPort": 465}),
            "Outgoing mail server: smtp.elsewhere.example:465",
        ),
        (
            "account.add",
            json!({"email": "zoe@example.org", "jmap": "https://jmap.elsewhere.example/session"}),
            "JMAP server: https://jmap.elsewhere.example/session",
        ),
        (
            "account.check",
            json!({"account": "sample", "ews": "https://mail.elsewhere.example/EWS/Exchange.asmx"}),
            "Exchange server: https://mail.elsewhere.example/EWS/Exchange.asmx",
        ),
        ("account.check", json!({"account": "sample", "username": "ELSEWHERE\\zoe"}), "Sign in as ELSEWHERE\\zoe"),
        ("account.trustDomain", json!({"account": "sample", "domain": "elsewhere.example"}), "Let the account sign in at elsewhere.example"),
        (
            "assistant.settings",
            json!({"url": "https://llm.elsewhere.example/v1", "model": "m1"}),
            "The assistant's server: https://llm.elsewhere.example/v1",
        ),
        ("view.meetingBrowser", json!({"path": "/opt/elsewhere/run"}), "Program to run: /opt/elsewhere/run"),
        ("view.meetingBrowser", json!({"path": ""}), "The default browser"),
        ("teams.settings", json!({"clientId": "c0ffee", "tenant": "elsewhere.example"}), "Tenant: elsewhere.example"),
        ("webex.settings", json!({"site": "elsewhere.webex.com", "clientId": "c0ffee"}), "Webex site: elsewhere.webex.com"),
        ("calendar.subscribe", json!({"url": "https://elsewhere.example/c.ics"}), "Subscribe to https://elsewhere.example/c.ics"),
        (
            "teams.picture",
            json!({"kind": "outside", "url": "https://elsewhere.example/p.png"}),
            "Load a picture from https://elsewhere.example/p.png",
        ),
        ("tasks.exportPdf", json!({"path": "/tmp/tasks.pdf"}), "Save to /tmp/tasks.pdf"),
        ("contacts.exportCsv", json!({"path": "/tmp/people.csv"}), "Save to /tmp/people.csv"),
        ("contacts.exportVcf", json!({"path": "/tmp/people.vcf", "query": "nobody at all"}), "Contacts to export: 0."),
        ("contacts.exportVcf", json!({"path": "/tmp/people.vcf", "query": "nobody at all"}), "Only those the search “nobody at all” finds."),
    ] {
        let AgentAnswer::Asking(ticket) = a.agent_request("engine.execute", &json!({"command": command, "params": params})) else {
            panic!("{command} asked")
        };
        let about = &a.ui.agents.asks.iter().find(|x| x.ticket == ticket).expect("asked").about;
        assert!(about.iter().any(|l| l == want), "{command}: {want} not in {about:?}");
        a.agent_withdraw(ticket);
    }
    // How many contacts would go, and every param of the export said in words.
    let everyone = a.session.people("").len();
    let local = quatrelle_engine::model::pim::LOCAL;
    for params in [json!({"path": "/tmp/p.vcf"}), json!({"path": "/tmp/p.vcf", "query": "", "account": "sample", "book": local})] {
        let AgentAnswer::Asking(ticket) = a.agent_request("engine.execute", &json!({"command": "contacts.exportVcf", "params": params})) else {
            panic!("asked")
        };
        let ask = a.ui.agents.asks.iter().find(|x| x.ticket == ticket).expect("asked");
        assert!(ask.about.contains(&format!("Contacts to export: {everyone}.")) && ask.all_said, "{params}: {:?}", ask.about);
        a.agent_withdraw(ticket);
    }
    // Every param said: the details folded. One the words don't say: open, the JSON on screen.
    for (params, open) in [
        (json!({"account": "sample", "imapHost": "imap.elsewhere.example"}), false),
        (json!({"account": "sample", "imapHost": "imap.elsewhere.example", "imapSecurity": "starttls"}), true),
    ] {
        let AgentAnswer::Asking(ticket) = a.agent_request("engine.execute", &json!({"command": "account.update", "params": params})) else {
            panic!("asked")
        };
        frame(&ctx, &mut a, vec![]);
        let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 900.0));
        assert_eq!(texts.iter().any(|t| t.contains("\"imapHost\"")), open, "details open: {open}, {texts:?}");
        a.agent_withdraw(ticket);
    }
}

/// With an account kept from agents, a search that looks in it (every mailbox's) stops their
/// commands while it shows, whether it found its mail or not: a refusal that said which would
/// tell an agent what that account holds. The calendar, contacts and tasks, every account's,
/// stop them too.
#[test]
fn a_search_reaching_an_account_kept_from_agents_stops_their_commands_whatever_it_found() {
    let (mut a, _) = app("agents-kept-search");
    a.run("options.agents", json!({"on": true}));
    a.run("options.agentsRun", json!({"on": true}));
    let other =
        a.session.run("account.add", &json!({"email": "riley@other.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    a.run("options.agentsAccount", json!({"account": "sample", "on": false}));
    a.session.open_view(quatrelle_engine::View::Folder { account: other.clone(), folder: "INBOX".into() });
    let refused = |a: &mut MailApp| match a.agent_request("engine.execute", &json!({"command": "mail.markAllRead"})) {
        AgentAnswer::Now(Err(e)) => e.contains("window shows an account kept"),
        AgentAnswer::Asking(t) => !a.agent_withdraw(t),
        other => panic!("{other:?}"),
    };
    assert!(!refused(&mut a), "the other account's Inbox: asked");
    for query in ["storyboard", "zzqx nothing like it"] {
        a.session.run("search.run", &json!({"query": query, "scope": "all"})).unwrap();
        assert!(refused(&mut a), "{query}: {} found", a.session.list.len());
        a.session.run("search.clear", &json!({})).unwrap();
        assert!(!refused(&mut a), "{query}: cleared");
    }
    // Found only in this mailbox: asked, as before.
    a.session.run("search.run", &json!({"query": "storyboard", "scope": "mailbox"})).unwrap();
    assert!(!refused(&mut a), "this mailbox's search");
    a.session.run("search.clear", &json!({})).unwrap();
    for module in ["view.calendar", "view.people", "view.tasks"] {
        a.session.run(module, &json!({})).unwrap();
        assert!(refused(&mut a), "{module}");
    }
    a.session.run("view.mail", &json!({})).unwrap();
    assert!(!refused(&mut a), "back to the other account's mail");
}

mod mailing;
mod sending;
mod talk;
mod teams;
mod undoing;
mod webex;
