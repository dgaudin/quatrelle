// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The File page: About Quatrelle, and checking for updates.

use super::*;

/// Check for updates, and what it found: a newer release to download (its installer for this
/// system, else its page) and what's new in it. Nothing installs by itself.
fn updates(s: &Session, t: &Tokens, update: &crate::UpdateState, failed: Option<&str>, itself: bool, ui: &mut Ui, acts: &mut Vec<Action>) {
    use quatrelle_engine::UpdateCheck;
    if s.jmap_only {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        let checking = s.update == UpdateCheck::Checking;
        if ui.add_enabled(!checking, egui::Button::new(tl!("Check for updates"))).clicked() {
            acts.push(Action::Run("app.checkUpdates", json!({})));
        }
        match &s.update {
            UpdateCheck::NotAsked => {}
            UpdateCheck::Checking => {
                ui.spinner();
                ui.label(RichText::new(tl!("Checking…")).color(t.dim));
            }
            UpdateCheck::UpToDate(_) => {
                ui.label(RichText::new(tl!("You have the newest version.")).color(t.dim));
            }
            UpdateCheck::Available(r) => {
                let name = r.tag.trim_start_matches('v').to_string();
                ui.label(RichText::new(tf!("Quatrelle {version} is available.", version = name)).color(t.text).strong());
                let target = if r.download.is_empty() { r.page.clone() } else { r.download.clone() };
                // Where this copy updates itself, the version comes in place (its progress is said
                // below); once on its way, or ready, there's nothing to download again.
                let on_its_way = matches!(update, crate::UpdateState::Downloading { .. } | crate::UpdateState::Ready { .. });
                if !on_its_way {
                    let button = widgets::accent_button(ui, Icon::Sync, "Download", t, true);
                    // The address is shown only where the click opens it.
                    if (if itself { button } else { button.on_hover_text(&target) }).clicked() {
                        acts.push(Action::UpdateNow(target));
                    }
                }
                if ui.link(tl!("What's new")).on_hover_text(&r.page).clicked() {
                    acts.push(Action::OpenUrl(r.page.clone()));
                }
            }
            UpdateCheck::Failed(e) => {
                ui.label(RichText::new(tf!("Couldn't check for updates: {error}", error = e)).color(t.danger));
            }
        }
    });
    // Why the update asked for couldn't be had: Download stays, to try again.
    if let (Some(why), UpdateCheck::Available(_)) = (failed, &s.update) {
        ui.label(RichText::new(tf!("Couldn't download the update: {error}", error = why)).color(t.danger));
    }
}

/// The form for a problem on Quatrelle's own page, `.github/ISSUE_TEMPLATE/bug.yml`: what it can say of
/// this copy is filled in, its version (and the commit it was built from) and the system. Nothing of the
/// accounts, nor of the computer.
fn report_address(version: &str, sha: Option<&str>) -> String {
    let system = if cfg!(target_arch = "wasm32") {
        "The browser version"
    } else if cfg!(windows) {
        "Windows"
    } else if cfg!(target_os = "freebsd") {
        "FreeBSD"
    } else if cfg!(target_os = "macos") {
        "macOS"
    } else {
        "Linux"
    };
    let version = sha.map_or_else(|| version.to_string(), |sha| format!("{version} ({sha})"));
    format!("{}/issues/new?template=bug.yml&version={}&system={}", super::REPOSITORY, in_query(&version), in_query(system))
}

/// `text` as the value of an address's query.
fn in_query(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

pub(super) fn about(
    s: &Session,
    t: &Tokens,
    (update, failed, itself): (&crate::UpdateState, Option<&str>, bool),
    ui: &mut Ui,
    acts: &mut Vec<Action>,
) {
    heading(ui, t, "About Quatrelle");
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
        ui.painter().rect_filled(r, 12.0, t.accent);
        icons::paint(ui.painter(), icons::centered(r, 34.0), Icon::Unread, egui::Color32::WHITE);
        ui.add_space(10.0);
        ui.vertical(|ui| {
            ui.label(RichText::new(tf!("Quatrelle {version}", version = env!("CARGO_PKG_VERSION"))).font(theme::bold(18.0)).color(t.text));
            ui.label(RichText::new(tf!("By {author} · MIT OR Apache-2.0", author = "Didier Gaudin")).color(t.dim));
        });
    });
    ui.add_space(10.0);
    updates(s, t, update, failed, itself, ui, acts);
    // A test build that updates itself: its next version on the way, or downloaded.
    match update {
        crate::UpdateState::Ready { version, .. } => {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(tf!("Quatrelle {version} is downloaded. It installs when you close Quatrelle.", version = version)).color(t.text),
                );
                if widgets::accent_button(ui, Icon::Sync, "Restart to update", t, true).clicked() {
                    acts.push(Action::RestartToUpdate);
                }
            });
        }
        crate::UpdateState::Downloading { version, done, total } => {
            ui.add_space(6.0);
            let percent = if *total > 0 { (done.saturating_mul(100) / total).min(100) } else { 0 };
            ui.label(RichText::new(tf!("Downloading Quatrelle {version}… {percent}%", version = version, percent = percent)).color(t.dim));
        }
        crate::UpdateState::None => {}
    }
    ui.add_space(14.0);
    for line in [
        "Local-first: mail is cached on this computer for fast offline search. Passwords stay in the system keychain.",
        "Quatrelle talks only to your own mail servers, over encrypted connections. Pictures from the web load only when you ask.",
        "Built in the open from the email standards: no code, icons or assets from other mail apps.",
    ] {
        ui.label(RichText::new(tl!(line)).color(t.dim));
        ui.add_space(4.0);
    }
    ui.add_space(8.0);
    let report = report_address(env!("CARGO_PKG_VERSION"), s.build_sha.as_deref());
    if ui.button(tl!("Report a problem…")).on_hover_text(&report).clicked() {
        acts.push(Action::OpenUrl(report));
    }
    ui.label(
        RichText::new(tl!("A form opens in your browser, with this version and your system filled in. Nothing is sent before you send it there."))
            .small()
            .color(t.dim),
    );
    ui.add_space(8.0);
    if ui.link(tl!("Source code and issues")).clicked() {
        acts.push(Action::OpenUrl(super::REPOSITORY.into()));
    }
    // Fonts built in from craft-fonts travel with their licences.
    if !crate::craft_fonts::CRAFT_FONTS.is_empty() {
        ui.add_space(12.0);
        ui.label(RichText::new(tl!("Fonts")).font(theme::bold(14.0)).color(t.text));
        for f in crate::craft_fonts::CRAFT_FONTS {
            egui::CollapsingHeader::new(RichText::new(format!("{} {} · {}", f.family, f.style, f.licence)).color(t.dim))
                .id_salt(("craft-font", f.family, f.style))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical().max_height(220.0).id_salt(("craft-font-licence", f.family, f.style)).show(ui, |ui| {
                        ui.label(RichText::new(f.licence_text).small().color(t.dim));
                    });
                });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{in_query, report_address};

    /// The fields it fills in are those of the form, by the ids it gives them.
    #[test]
    fn the_form_for_a_problem_says_the_version_and_the_system() {
        let form = include_str!("../../../../../.github/ISSUE_TEMPLATE/bug.yml");
        for id in ["version", "system"] {
            // By lines: a copy of the repository on Windows ends them its own way.
            assert!(form.lines().any(|l| l.trim() == format!("id: {id}")), "{id}");
        }
        let url = report_address("1.14.0", Some("3d3a44a37"));
        assert!(
            url.starts_with("https://github.com/dgaudin/quatrelle/issues/new?template=bug.yml&version=1.14.0%20%283d3a44a37%29&system="),
            "{url}"
        );
        let system = url.rsplit('=').next().unwrap().replace("%20", " ");
        assert!(form.contains(&system) || cfg!(target_os = "macos"), "{system}");
        assert!(report_address("1.14.0", None).contains("&version=1.14.0&"));
        assert_eq!(in_query("a&b=c #é"), "a%26b%3Dc%20%23%C3%A9");
    }
}
