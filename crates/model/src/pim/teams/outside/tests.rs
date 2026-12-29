// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
use super::super::{ADDRESS_MAX, ChatRow, Lobby, MeetingAccess, NotCreated, Outgoing, Presenters, TeamsMeetingFields, Unsent};
use super::*;

const ANA: &str = "00000000-0000-4000-8000-0000000000a1";
const HERS: &str = "00000000-0000-4000-8000-00000000fafa";
const OURS: &str = "00000000-0000-4000-8000-00000000c0c0";

fn ana() -> Person {
    Person { id: ANA.into(), name: "Ana Exemple".into(), address: "ana@client.example".into(), ..Person::default() }
}

/// Ana, met in a conversation, in her own organisation.
fn met() -> Person {
    Person { tenant: Some(HERS.into()), ..ana() }
}

/// Ana, known by her address alone.
fn typed() -> Person {
    Person { id: String::new(), name: "ana@client.example".into(), tenant: Some("client.example".into()), ..ana() }
}

#[test]
fn an_address_that_could_leave_its_quotes_is_refused() {
    for (typed, domain) in [
        ("a@b.co", "b.co"),
        ("vera.o'neil+work@client.example", "client.example"),
        (" ana@client.example\t", "client.example"),
        ("é@client.example", "client.example"),
        ("ana@CLIENT.Example", "client.example"),
        ("ana@a-b.xn--exmple-cua.example", "a-b.xn--exmple-cua.example"),
        ("ana@10.example", "10.example"),
    ] {
        let a = outside_address(typed).unwrap_or_else(|| panic!("{typed}"));
        assert_eq!((a.as_str(), a.domain()), (typed.trim(), domain));
    }
    let long = format!("{}@b.example", "a".repeat(OUTSIDE_MAX - 10));
    assert_eq!(long.len(), OUTSIDE_MAX);
    assert!(outside_address(&long).is_some());
    let longer = format!("a{long}");
    let label = format!("ana@{}.example", "a".repeat(64));
    for bad in [
        "",
        "a@",
        "@client.example",
        "client.example",
        "a@b@client.example",
        "a b@client.example",
        "a@client.example\nx",
        "a\u{0}@client.example",
        "a\u{202e}@client.example",
        "a\u{200b}@client.example",
        "a\u{2060}@client.example",
        "a\u{ad}@client.example",
        "a\u{e0041}@client.example",
        // What ends the quoted name, or begins another part of a link.
        "x')/messages?a=(",
        "a@client.example')/messages?a=(",
        "a@client.example')",
        "a,b@client.example",
        "a:b@client.example",
        "a/b@client.example",
        "a\\b@client.example",
        "a?b@client.example",
        "a#b@client.example",
        "a&b@client.example",
        "a=b@client.example",
        "a%27@client.example",
        "\"a\"@client.example",
        "<a@client.example>",
        "a(b)@client.example",
        // No domain an organisation has.
        "a@localhost",
        "a@client",
        "a@client..example",
        "a@.example",
        "a@client.example.",
        "a@-client.example",
        "a@client-.example",
        "a@127.0.0.1",
        "a@10.1",
        "a@[127.0.0.1]",
        "a@[::1]",
        "a@exämple.example",
        "a@client_x.example",
        "a@client.example;x",
        label.as_str(),
        longer.as_str(),
    ] {
        assert!(outside_address(bad).is_none(), "{bad:?}");
        assert!(!outside_address_ok(bad), "{bad:?}");
    }
    // Graph's own must be right as it is: nothing is let go around it.
    assert!(outside_address_ok("ana@client.example") && !outside_address_ok(" ana@client.example"));
}

/// Inside `users('…')`, whatever the address holds is one name: its apostrophes doubled, and nothing
/// left that means anything in an address.
#[test]
fn an_address_is_one_name_inside_its_quotes() {
    let a = outside_address("vera.o'neil+work;x*@client.example").unwrap();
    assert_eq!(a.bound_as(true), "vera.o%27%27neil%2Bwork%3Bx%2A%40client.example");
    assert_eq!(a.bound_as(false), "vera.o%27%27neil%2Bwork%3Bx%2A@client.example");
    assert_eq!(a.bound(), a.bound_as(assumed::AT_ENCODED));
    assert_eq!(outside_address("é@client.example").unwrap().bound_as(true), "%C3%A9%40client.example");
}

#[test]
fn a_domain_is_a_name_on_the_internet() {
    assert_eq!(plain_domain("Client.EXAMPLE").as_deref(), Some("client.example"));
    let longest = format!("{}.example", vec!["a".repeat(60); 4].join("."));
    assert!(longest.len() <= 253 && plain_domain(&longest).is_some());
    for bad in
        ["", ".", "example", "a.", ".a", "a..b", "a b.example", "1.2.3.4", "1.2", "a.example/x", "a.example:443", "é.example", &"a.".repeat(140)]
    {
        assert_eq!(plain_domain(bad), None, "{bad:?}");
    }
}

/// Who a person is comes from one place only: nothing that doesn't agree is used, and someone of
/// another organisation is never one of the directory's.
#[test]
fn a_person_is_reached_one_way_or_not_at_all() {
    assert_eq!(ana().reached(), Some(Reached::Directory { id: ANA, guest: false }));
    assert_eq!(Person { guest: true, ..ana() }.reached(), Some(Reached::Directory { id: ANA, guest: true }));
    assert_eq!(met().reached(), Some(Reached::Met { id: ANA, organisation: HERS }));
    assert_eq!(typed().reached(), Some(Reached::Typed { address: outside_address("ana@client.example").unwrap() }));
    for p in [ana(), met(), typed()] {
        assert!(person_ok(&p), "{p:?}");
        assert_eq!(p.outside(), p.tenant.is_some());
    }
    for bad in [
        Person { id: String::new(), ..ana() },
        Person { id: "users/x".into(), ..met() },
        Person { id: "x')/messages?a=(".into(), ..met() },
        // An organisation that isn't an id: a domain goes with an address typed alone.
        Person { tenant: Some("client.example".into()), ..met() },
        Person { tenant: Some(String::new()), ..met() },
        Person { tenant: Some(format!("{HERS}/x")), ..met() },
        // An address nobody could check: shown beside the name, it is what tells who they are.
        Person { address: String::new(), ..met() },
        Person { address: "ana@client.example, x@y.example".into(), ..met() },
        Person { address: "ana@localhost".into(), ..met() },
        // A guest is of the user's own organisation, under another identity.
        Person { guest: true, ..met() },
        Person { guest: true, ..typed() },
        // Typed: the domain is the address's own.
        Person { tenant: Some("other.example".into()), ..typed() },
        Person { tenant: Some("CLIENT.example".into()), ..typed() },
        Person { tenant: Some(HERS.into()), ..typed() },
        Person { tenant: None, ..typed() },
        Person { address: " ana@client.example".into(), ..typed() },
        Person { address: "a@b@client.example".into(), ..typed() },
        // Shown on one line, as it is.
        Person { name: String::new(), ..typed() },
        Person { name: "Ana\nExemple".into(), ..met() },
        Person { name: "Ana\u{202e}Exemple".into(), ..met() },
    ] {
        assert!(!person_ok(&bad), "{bad:?}");
    }
    // The directory's addresses are Graph's own: shown, never put in an address.
    assert!(person_ok(&Person { address: String::new(), ..ana() }));
    assert!(person_ok(&Person { address: "a".repeat(ADDRESS_MAX), ..ana() }));
}

#[test]
fn a_person_kept_from_before_is_one_of_the_directory() {
    let before = format!(r#"{{"id":"{ANA}","name":"Ana Exemple","address":"ana@client.example","guest":true}}"#);
    let p: Person = serde_json::from_str(&before).unwrap();
    assert_eq!(p, Person { guest: true, ..ana() });
    assert_eq!(serde_json::to_string(&p).unwrap(), before, "and is written as before");
    let back: Person = serde_json::from_str(&serde_json::to_string(&met()).unwrap()).unwrap();
    assert_eq!(back, met());
}

#[test]
fn a_person_is_told_by_id_else_by_address_whatever_the_capitals() {
    assert_eq!(person_key(&Person { id: ANA.to_uppercase(), ..ana() }), ANA);
    assert_eq!(person_key(&met()), ANA);
    assert_eq!(person_key(&Person { address: "Ana@Client.example".into(), ..typed() }), "ana@client.example");
}

/// What nobody proves is never a colleague, nor someone who can be written to.
#[test]
fn a_member_is_the_person_graph_proves_or_nobody() {
    let member = |tenant: Option<&str>, address: &str, roles: &[&str]| Member {
        user_id: ANA.into(),
        name: "Ana Exemple".into(),
        address: address.into(),
        kind: "aadUserConversationMember".into(),
        tenant_id: tenant.map(Into::into),
        roles: roles.iter().map(ToString::to_string).collect(),
    };
    let hers = "ana@client.example";
    assert_eq!(member_person(&member(Some(OURS), hers, &["owner"]), OURS), Some(ana()));
    assert_eq!(member_person(&member(Some(&OURS.to_uppercase()), hers, &["Guest"]), OURS), Some(Person { guest: true, ..ana() }));
    assert_eq!(member_person(&member(Some(HERS), hers, &["owner"]), OURS), Some(met()));
    // A colleague is known by their id: an address that isn't one is let go, and hides nobody.
    let unnamed = Member { name: "\u{202e}".into(), ..member(Some(HERS), hers, &[]) };
    assert_eq!(member_person(&unnamed, OURS).map(|p| p.name).as_deref(), Some(hers));
    assert_eq!(member_person(&member(Some(OURS), "a b", &[]), OURS).map(|p| p.address).as_deref(), Some(""));
    // No organisation said, the user's own not known, another's guest, an organisation or an address that
    // isn't one, an account that isn't an organisation's, an id that isn't one.
    for (m, ours) in [
        (member(None, hers, &["owner"]), OURS),
        (member(Some(OURS), hers, &["owner"]), ""),
        (member(Some(HERS), hers, &["guest"]), OURS),
        (member(Some("client.example"), hers, &["owner"]), OURS),
        (member(Some(HERS), "", &["owner"]), OURS),
        (member(Some(HERS), "ana@client.example,eve@evil.example", &["owner"]), OURS),
        (Member { kind: "microsoftAccountUserConversationMember".into(), ..member(Some(HERS), hers, &["owner"]) }, OURS),
        (Member { user_id: "x')/messages".into(), ..member(Some(OURS), hers, &["owner"]) }, OURS),
    ] {
        assert_eq!(member_person(&m, ours), None, "{m:?}");
    }
}

/// Someone met and the same by their address are one; a guest at that address is another identity.
#[test]
fn a_person_is_there_once_by_who_they_are_or_where() {
    let guest = Person { id: OURS.into(), guest: true, ..ana() };
    let bruno = Person { id: HERS.into(), ..ana() };
    assert!(once_each(&[]) && once_each(&[met(), guest.clone(), bruno]) && once_each(&[typed(), guest]));
    let upper = Person { id: ANA.to_uppercase(), ..ana() };
    for twice in [[ana(), upper], [met(), met()], [met(), typed()], [typed(), Person { address: "ANA@client.example".into(), ..typed() }]] {
        assert!(!once_each(&twice), "{twice:?}");
    }
}

#[test]
fn an_address_typed_is_someone_outside_and_nobody_elses() {
    let own =
        own_domains(&TeamsSettings { address: "me@Contoso.example".into(), tenant: "contoso.onmicrosoft.com".into(), ..TeamsSettings::default() });
    assert_eq!(own, ["contoso.example", "contoso.onmicrosoft.com"]);
    let same = TeamsSettings { address: "me@contoso.example".into(), tenant: "contoso.example".into(), ..TeamsSettings::default() };
    assert_eq!(own_domains(&same), ["contoso.example"]);
    // An id, `organizations`, no address yet: nothing is known.
    for tenant in ["", "organizations", OURS] {
        assert_eq!(own_domains(&TeamsSettings { tenant: tenant.into(), ..TeamsSettings::default() }), [""; 0]);
    }

    let p = typed_person(" Ana@Client.example ", &own).unwrap();
    assert_eq!(p, Person { name: "Ana@Client.example".into(), address: "Ana@Client.example".into(), ..typed() });
    // Someone of the organisation: the directory has them. Not a whole address: a search.
    for none in ["paul@contoso.example", "paul@CONTOSO.onmicrosoft.com", "ana", "ana@client", "ana@client.example paul", "x')/messages?a=(@b.example"]
    {
        assert_eq!(typed_person(none, &own), None, "{none}");
    }
    // A name longer than the window shows is cut; the address stays whole.
    let long = format!("{}@client.example", "a".repeat(200));
    let p = typed_person(&long, &own).unwrap();
    assert!(person_ok(&p) && p.address == long && p.name.ends_with('…'));
}

/// Graph documents no way to write to a personal account: nothing is asked, and it is said.
#[test]
fn a_personal_address_is_nobody_graph_reaches() {
    for a in ["ana@gmail.com", "ana@OUTLOOK.com"] {
        assert_eq!(typed_person(a, &[]), None, "{a}");
        assert_eq!(personal_address(a).unwrap().as_str(), a);
    }
    assert!(personal_address("ana@client.example").is_none() && personal_address("gmail.com").is_none());
}

#[test]
fn a_foreign_drive_is_another_organisations_and_nothing_else() {
    let own = Some("contoso-my.sharepoint.com");
    for theirs in ["client-my.sharepoint.com", "client.sharepoint.com", "CLIENT.SharePoint.com", "a.b.sharepoint.com", "contosoevil.sharepoint.com"] {
        assert!(foreign_drive(theirs, own), "{theirs}");
        assert!(!foreign_drive(theirs, None) && !foreign_drive(theirs, Some("")), "{theirs}: the user's own isn't known");
    }
    for not in [
        // The user's own OneDrive, and their organisation's site.
        "contoso-my.sharepoint.com",
        "CONTOSO-MY.sharepoint.com",
        "contoso.sharepoint.com",
        // Links to another site.
        "x.sharepoint.com.evil.example",
        "evilsharepoint.com",
        "sharepoint.com",
        ".sharepoint.com",
        "x..sharepoint.com",
        "client-my.sharepoint.com.",
        "client-my.sharepoint.com:443",
        "a@client-my.sharepoint.com",
        "client-my.sharepoint.com/x",
        "client-my.sharepoint.example",
        "",
    ] {
        assert!(!foreign_drive(not, own), "{not}");
    }
    // A drive of another shape has no site to tell.
    assert!(own_drive("files.example", "files.example") && !own_drive("files", "files.example") && !own_drive("", ""));
}

/// The page a browser is handed to share a file on: the user's own drive's, nothing that only looks it.
#[test]
fn a_files_page_is_on_the_users_own_drive() {
    const DRIVE: &str = "contoso-my.sharepoint.com";
    for ok in [
        "https://contoso-my.sharepoint.com/personal/me/_layouts/15/Doc.aspx?sourcedoc=%7B1%7D&file=offer.docx",
        "HTTPS://Contoso-My.SharePoint.com/personal/me/offer.pdf",
    ] {
        assert!(own_drive_page(ok, DRIVE), "{ok}");
    }
    let long = format!("https://{DRIVE}/{}", "a".repeat(2048));
    for bad in [
        "http://contoso-my.sharepoint.com/x",
        "https://contoso.sharepoint.com/x",
        "https://client-my.sharepoint.com/x",
        "https://contoso-my.sharepoint.com.evil.example/x",
        "https://contoso-my.sharepoint.com@evil.example/x",
        "https://evil.example\\@contoso-my.sharepoint.com/x",
        "https://contoso-my.sharepoint.com:8443/x",
        "https://contoso-my.sharepoint.com/a b",
        // One a browser and what checks an address elsewhere don't read alike (found by fuzzing).
        "https://contoso-my.sharepoint.com/personal/me/l/meetu_\\rosoft.com/l/x@thread.v2/1",
        "javascript:alert(1)",
        "contoso-my.sharepoint.com/x",
        "",
        long.as_str(),
    ] {
        assert!(!own_drive_page(bad, DRIVE), "{bad:?}");
    }
    assert!(!own_drive_page("https:///x", "") && !own_drive_page("https://localhost/x", "localhost"));
}

/// The image of a file is shown without a click only from the user's own organisation's drives, by its
/// name: any other address is one its sender chose, to be told of who reads.
#[test]
fn a_files_image_is_shown_from_the_organisations_own_drives_alone() {
    const DRIVE: &str = "contoso-my.sharepoint.com";
    let file = |name: &str, url: &str| Attachment::File { id: "f1".into(), name: name.into(), url: url.into(), size: None };
    let on_drive = "https://contoso-my.sharepoint.com/personal/ana/roof";
    for name in ["roof.png", "roof.JPG", "roof.jpeg", "roof.gif", "roof.WebP", "a.b.png"] {
        assert_eq!(shown_image(&file(name, on_drive), Some(DRIVE)), Some(on_drive), "{name}");
    }
    for name in ["roof.svg", "roof.pdf", "roof.png.exe", "roof.heic", "png", "roof", ""] {
        assert_eq!(shown_image(&file(name, on_drive), Some(DRIVE)), None, "{name:?}");
    }
    let site = "HTTPS://Contoso.SharePoint.com/sites/team/roof.png";
    assert_eq!(shown_image(&file("roof.png", site), Some(DRIVE)), Some(site), "the organisation's SharePoint");
    for url in [
        "https://fabrikam-my.sharepoint.com/personal/ana/roof.png",
        "https://fabrikam.sharepoint.com/roof.png",
        "https://pictures.example/roof.png",
        "http://contoso-my.sharepoint.com/roof.png",
        "https://contoso-my.sharepoint.com:8443/roof.png",
        "https://contoso-my.sharepoint.com@pictures.example/roof.png",
        "https://ana@contoso-my.sharepoint.com/roof.png",
        "https://contoso-my.sharepoint.com.pictures.example/roof.png",
        "https://pictures.example\\@contoso-my.sharepoint.com/roof.png",
        "https://pictures.example/?u=https://contoso-my.sharepoint.com/roof.png",
        "contoso-my.sharepoint.com/roof.png",
        "",
    ] {
        assert_eq!(shown_image(&file("roof.png", url), Some(DRIVE)), None, "{url:?}");
    }
    // Whose drive is the user's isn't known: nothing is.
    assert_eq!(shown_image(&file("roof.png", on_drive), None), None);
    assert_eq!(shown_image(&file("roof.png", on_drive), Some("")), None);
    let unnamed = Attachment::File { id: String::new(), name: "roof.png".into(), url: on_drive.into(), size: None };
    assert_eq!(shown_image(&unnamed, Some(DRIVE)), None);
    assert_eq!(shown_image(&Attachment::Hosted { id: "h1".into() }, Some(DRIVE)), None);
}

#[test]
fn a_link_to_begin_a_conversation_names_who_was_asked_for_and_no_one_else() {
    let link = teams_new_chat_link(&["ana@client.example", " vera.o'neil+work@client.example", "ANA@client.example"], OURS).unwrap();
    assert_eq!(
        link,
        format!("https://teams.microsoft.com/l/chat/0/0?tenantId={OURS}&users=ana%40client.example,vera.o%27neil%2Bwork%40client.example")
    );
    // A personal address too: Teams itself can reach it.
    assert!(teams_new_chat_link(&["ana@gmail.com"], OURS).is_some());
    let many: Vec<String> = (0..21).map(|i| format!("a{i}@client.example")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    assert!(teams_new_chat_link(&many[..20], OURS).is_some() && teams_new_chat_link(&many, OURS).is_none());
    assert!(teams_new_chat_link(&[], OURS).is_none());
    for bad in ["ana@client.example&topicName=x", "ana@client.example,paul@client.example", "ana@localhost", ""] {
        assert!(teams_new_chat_link(&["ana@client.example", bad], OURS).is_none(), "{bad}");
    }
    for bad in ["", "contoso.example", "x&users=paul@client.example"] {
        assert!(teams_new_chat_link(&["ana@client.example"], bad).is_none(), "{bad}");
    }
    // Longer than a browser is handed: none, never one cut.
    let long: Vec<String> = (0..20).map(|i| format!("{i}{}@client.example", "a".repeat(200))).collect();
    let long: Vec<&str> = long.iter().map(String::as_str).collect();
    assert_eq!(teams_new_chat_link(&long, OURS), None);
}

#[test]
fn two_links_join_the_same_meeting_whoever_wrote_them() {
    const GRAPH: &str = "https://teams.microsoft.com/l/meetup-join/19%3ameeting_Abc%40thread.v2/0?context=%7b%22Tid%22%3a%22t%22%7d";
    for same in [
        GRAPH,
        " https://teams.microsoft.com/l/meetup-join/19:meeting_Abc@thread.v2/0",
        "HTTPS://Teams.Microsoft.com/L/Meetup-Join/19%3Ameeting_Abc%40thread.v2/1719400000000?context=x",
        "https://teams.microsoft.com:443/l/meetup-join/19%3ameeting_Abc%40thread.v2",
    ] {
        assert!(same_meeting(GRAPH, same) && same_meeting(same, GRAPH), "{same}");
    }
    for other in [
        "https://teams.microsoft.com/l/meetup-join/19%3ameeting_abc%40thread.v2/0",
        "https://teams.microsoft.com/l/meetup-join/19%3ameeting_Abcd%40thread.v2/0",
        "https://teams.microsoft.com/meet/19%3ameeting_Abc%40thread.v2",
        // Not Teams' own: it names nothing, whatever it says.
        "https://teams.microsoft.com.evil.example/l/meetup-join/19%3ameeting_Abc%40thread.v2/0",
        "https://evil.example/l/meetup-join/19%3ameeting_Abc%40thread.v2/0",
        "http://teams.microsoft.com/l/meetup-join/19%3ameeting_Abc%40thread.v2/0",
        "https://teams.microsoft.com/l/chat/19%3ameeting_Abc%40thread.v2/0",
        "",
    ] {
        assert!(!same_meeting(GRAPH, other) && !same_meeting(other, GRAPH), "{other}");
    }
    assert!(same_meeting("https://teams.microsoft.com/meet/2412345?p=a", "https://teams.microsoft.com/meet/2412345?p=b"));
    assert!(!same_meeting("https://teams.microsoft.com/meet/2412345", "https://teams.microsoft.com/meet/2412346"));
    // Two links that name no meeting are not the same one.
    for nothing in ["", "https://teams.microsoft.com/", "https://teams.microsoft.com/meet/", "https://teams.microsoft.com/l/meetup-join//0", "x"] {
        assert!(!same_meeting(nothing, nothing), "{nothing}");
    }
}

#[test]
fn a_meetings_conversation_is_found_by_its_link_or_its_thread() {
    const LINK: &str = "https://teams.microsoft.com/l/meetup-join/19%3ameeting_Abc%40thread.v2/0";
    const SHORT: &str = "https://teams.microsoft.com/meet/2412345?p=a";
    assert!(chat_of_meeting("19:x@thread.v2", Some(LINK), LINK));
    assert!(chat_of_meeting("19:x@thread.v2", Some(SHORT), SHORT));
    assert_eq!(chat_of_meeting("19:meeting_Abc@thread.v2", None, LINK), assumed::THREAD_IS_CHAT);
    assert!(!chat_of_meeting("19:x@thread.v2", None, LINK) && !chat_of_meeting("19:x@thread.v2", Some(SHORT), LINK));
    assert!(!chat_of_meeting("", None, "") && !chat_of_meeting("19:x@thread.v2", Some(""), ""));
}

#[test]
fn who_may_come_in_is_one_of_a_closed_list() {
    for l in Lobby::ALL {
        assert_eq!((Lobby::of_id(l.id()), Lobby::of_graph(l.graph())), (Some(l), Some(l)));
        assert_eq!(serde_json::to_value(l).unwrap(), l.id());
    }
    for p in Presenters::ALL {
        assert_eq!((Presenters::of_id(p.id()), Presenters::of_graph(p.graph())), (Some(p), Some(p)));
        assert_eq!(serde_json::to_value(p).unwrap(), p.id());
    }
    for unknown in ["", "invited", "Everyone", "unknownFutureValue", "roleIsPresenter"] {
        assert_eq!((Lobby::of_graph(unknown), Lobby::of_id(unknown)), (None, None), "{unknown}");
        assert_eq!((Presenters::of_graph(unknown), Presenters::of_id(unknown)), (None, None), "{unknown}");
    }
    // Nothing chosen says nothing, of a meeting's fields too: nobody is let in by a default.
    assert!(MeetingAccess::default().is_unset());
    assert_eq!(serde_json::to_string(&MeetingAccess::default()).unwrap(), "{}");
    let kept: TeamsMeetingFields = serde_json::from_str(r#"{"title":"Budget","start":1,"end":2}"#).unwrap();
    assert!(kept.access.is_unset());
    assert_eq!(serde_json::to_string(&kept).unwrap(), r#"{"title":"Budget","start":1,"end":2}"#);
}

/// What the copy and the window's settings kept before still reads, and says nothing new.
#[test]
fn what_was_kept_before_still_reads() {
    let row = ChatRow { id: "19:a@thread.v2".into(), ..ChatRow::default() };
    let written = serde_json::to_string(&row).unwrap();
    assert!(!["stranger", "foreign", "join_url"].iter().any(|k| written.contains(k)), "{written}");
    assert_eq!(serde_json::from_str::<ChatRow>(&written).unwrap(), row);
    let out = serde_json::to_string(&Outgoing::default()).unwrap();
    assert!(!["refused", "page"].iter().any(|k| out.contains(k)), "{out}");
    assert_eq!(serde_json::from_str::<Outgoing>(&out).unwrap(), Outgoing::default());
    // Files went to everyone in a chat: they still do.
    assert!(serde_json::from_str::<TeamsSettings>("{}").unwrap().files_outside);
    assert_eq!(serde_json::to_value(NotCreated::Outside).unwrap(), serde_json::json!({"notCreated": "outside"}));
    assert_eq!(serde_json::to_value(Unsent::OutsideNotShared).unwrap(), serde_json::json!({"unsent": "outsideNotShared"}));
}

/// A conversation is of the user's own organisation when it says so, whatever its capitals; never while one of the
/// two isn't known.
#[test]
fn a_conversation_is_made_here_only_when_it_says_so() {
    const OURS: &str = "00000000-0000-4000-8000-00000000c0c0";
    assert!(assumed::made_here(Some(OURS), OURS) && assumed::made_here(Some(&OURS.to_uppercase()), OURS));
    for (tenant, ours) in [(None, OURS), (Some(""), ""), (None, ""), (Some("00000000-0000-4000-8000-00000000fafa"), OURS), (Some(OURS), "")] {
        assert!(!assumed::made_here(tenant, ours), "{tenant:?} {ours:?}");
    }
}
