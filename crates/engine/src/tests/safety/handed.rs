// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a file handed to another app to be opened (an attachment, an appointment's file)
//! is read-only, as Outlook hands one over: changed in that app, it's saved elsewhere (the app
//! asks where). Writable, it was saved in place, in the folder Quatrelle clears of what it handed
//! as it closes, and the changes went with it.

use quatrelle_model::ical::CalEvent;
use quatrelle_model::vcard::base64_encode;

use super::*;

fn read_only(path: &std::path::Path) -> bool {
    std::fs::metadata(path).unwrap().permissions().readonly()
}

#[test]
fn a_file_handed_to_be_opened_is_read_only() {
    let mut s = sample_session("handed-read-only");
    let k = key_of(&s, "Storyboard review on Thursday");
    s.run("list.open", &k).unwrap();
    s.run("message.read", &json!({})).unwrap();
    let folder = crate::store::scratch_dir("open").expect("a folder of files handed to other apps");
    let handed = folder.join(format!("colour-key-{}.png", std::process::id()));
    let save = |s: &mut Session, path: &std::path::Path, open: bool| {
        s.run("attachment.save", &json!({"index": 0, "path": path.to_string_lossy(), "open": open})).map(|_| ())
    };
    save(&mut s, &handed, true).unwrap();
    assert!(read_only(&handed), "an attachment opened is handed over read-only");
    // Opened again: the copy handed before is written over.
    save(&mut s, &handed, true).unwrap();
    assert!(read_only(&handed));
    // Dragged out (a copy, as saving) from there: written over, and the user's to change.
    save(&mut s, &handed, false).unwrap();
    assert!(!read_only(&handed), "a copy dragged out is the user's");
    // Saved where the user said: theirs to change.
    let out = s.store.as_ref().unwrap().root().join("saved.png");
    save(&mut s, &out, false).unwrap();
    assert!(!read_only(&out));
    // An appointment's file opened: read-only too.
    let start = s.clock.now + 86_400;
    let file = format!("ATTACH;FMTTYPE=application/pdf;ENCODING=BASE64;VALUE=BINARY;X-FILENAME=\"agenda.pdf\":{}", base64_encode(b"%PDF-1"));
    let event = CalEvent { uid: "handed-1".into(), summary: "Review".into(), start, end: start + 3600, extra: vec![file], ..Default::default() };
    s.create_event(None, None, event).unwrap();
    let agenda = folder.join(format!("agenda-{}.pdf", std::process::id()));
    s.run("event.saveFile", &json!({"uid": "handed-1", "index": 0, "path": agenda.to_string_lossy(), "open": true})).unwrap();
    assert_eq!(std::fs::read(&agenda).unwrap(), b"%PDF-1");
    assert!(read_only(&agenda), "an appointment's file opened is handed over read-only");
    for path in [&handed, &agenda] {
        let _ = std::fs::remove_file(path);
    }
    done(s);
}
