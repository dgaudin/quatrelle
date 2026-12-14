// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Which release File › About offers, and which one a copy updates itself to.

use super::*;

/// The same version's release comes after its own test builds, whatever the test build's number.
#[test]
fn a_release_ranks_after_its_test_builds() {
    use quatrelle_model::job::Release;
    let r = |tag: &str, version: &str, build: u32, pre: bool| Release { tag: tag.into(), version: version.into(), build, pre, ..Default::default() };
    let list = vec![r("v1.10.0-test.3", "1.10.0", 3, true), r("v1.10.0", "1.10.0", 0, false)];
    assert_eq!(crate::newer_release("1.9.0", None, &list, false).map(|r| r.tag.as_str()), Some("v1.10.0"));
    let reversed: Vec<Release> = list.iter().rev().cloned().collect();
    assert_eq!(crate::newer_release("1.9.0", None, &reversed, false).map(|r| r.tag.as_str()), Some("v1.10.0"));
}

/// The stable channel never offers a pre-release, even a newer one.
#[test]
fn the_stable_channel_skips_pre_releases() {
    use quatrelle_model::job::Release;
    let pre = Release { tag: "v1.10.0-test.3".into(), version: "1.10.0".into(), build: 3, pre: true, ..Default::default() };
    let list = vec![pre];
    assert_eq!(crate::newer_release("1.9.0", None, &list, true), None);
    assert!(crate::newer_release("1.9.0", None, &list, false).is_some());
    let both = vec![list[0].clone(), Release { tag: "v1.9.1".into(), version: "1.9.1".into(), ..Default::default() }];
    assert_eq!(crate::newer_release("1.9.0", None, &both, true).map(|r| r.tag.as_str()), Some("v1.9.1"));
}

/// GitHub's pre-release flag isn't signed: a tag with a suffix, or a test build's number, is a
/// pre-release for the stable channel even when the flag says otherwise.
#[test]
fn the_stable_channel_skips_a_suffixed_tag_even_unmarked() {
    use quatrelle_model::job::Release;
    let rc = Release { tag: "v1.10.0-rc.1".into(), version: "1.10.0".into(), pre: false, ..Default::default() };
    let test = Release { tag: "v1.10.0-test.3".into(), version: "1.10.0".into(), build: 3, pre: false, ..Default::default() };
    let numbered = Release { tag: "v1.10.0".into(), version: "1.10.0".into(), build: 3, pre: false, ..Default::default() };
    for r in [&rc, &test, &numbered] {
        assert_eq!(crate::newer_release("1.9.0", None, std::slice::from_ref(r), true), None, "{}", r.tag);
        assert!(crate::newer_release("1.9.0", None, std::slice::from_ref(r), false).is_some());
    }
    let plain = Release { tag: "v1.9.1".into(), version: "1.9.1".into(), ..Default::default() };
    let list = vec![rc, plain];
    assert_eq!(crate::newer_release("1.9.0", None, &list, true).map(|r| r.tag.as_str()), Some("v1.9.1"));
}

/// Issue #1 (an Update button): Quatrelle's releases are test builds of a version; a newer
/// version is an update, and so is a later test build of this one when this build is an earlier
/// test build (known by its commit). A developer's build, ahead or level, is up to date.
#[test]
fn update_checks_tell_newer_releases_and_test_builds() {
    use quatrelle_model::job::Release;
    let r = |tag: &str, version: &str, build: u32, commit: &str| Release {
        tag: tag.into(),
        version: version.into(),
        build,
        commit: commit.into(),
        page: format!("https://github.com/dgaudin/quatrelle/releases/tag/{tag}"),
        download: String::new(),
        ..Default::default()
    };
    let sha15 = "8bdba5ceb26a8b910102731c634d6998b8ab25d1";
    let sha14 = "23c7fb53b86cce9856b1b9fc76bf32f9ef397b83";
    let list = vec![r("v0.19.0-test.15", "0.19.0", 15, sha15), r("v0.19.0-test.14", "0.19.0", 14, sha14), r("v0.18.0-test.13", "0.18.0", 13, "")];
    let newer = |version: &str, sha: Option<&str>| crate::newer_release(version, sha, &list, false).map(|r| r.tag.clone());
    assert_eq!(newer("0.18.0", None).as_deref(), Some("v0.19.0-test.15"), "a newer version");
    assert_eq!(newer("0.19.0", Some(sha14)).as_deref(), Some("v0.19.0-test.15"), "a later test build of this version");
    assert_eq!(newer("0.19.0", Some(&sha14[..9])).as_deref(), Some("v0.19.0-test.15"), "a short commit");
    assert_eq!(newer("0.19.0", Some(sha15)), None, "this is the newest");
    assert_eq!(newer("0.19.0", None), None, "a developer's build of the newest version");
    assert_eq!(newer("0.20.0", Some("0123456789abcdef")), None, "a developer's build ahead");
    assert_eq!(newer("1.0", None), None);
    assert_eq!(crate::newer_release("0.19.0", None, &[], false), None);

    // The command asks the network side; the answer decides what File › About shows.
    let mut s = sample_session("updates");
    s.run("app.checkUpdates", &json!({})).unwrap();
    assert_eq!(s.update, crate::UpdateCheck::Checking);
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::CheckUpdates)));
    let ahead = vec![r("v99.0.0", "99.0.0", 0, "")];
    s.apply(Event::Releases { releases: ahead, error: None });
    assert!(matches!(&s.update, crate::UpdateCheck::Available(r) if r.version == "99.0.0"));
    s.apply(Event::Releases { releases: list.clone(), error: None });
    assert!(matches!(&s.update, crate::UpdateCheck::UpToDate(_)), "{:?}", s.update);
    s.apply(Event::Releases { releases: Vec::new(), error: Some("offline".into()) });
    assert_eq!(s.update, crate::UpdateCheck::Failed("offline".into()));
    done(s);
}
