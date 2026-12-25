// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What classic Outlook really writes, in French: its ninety-two columns, the ones it always fills,
//! and its own card, vCard 2.1.

use super::outlook::{address, numbers};
use super::*;

/// The columns of a real export, `;` between them here.
const COLUMNS: &str = concat!(
    "Titre;Prénom;Deuxième prénom;Nom;Suffixe;Société;Service;Titre;Rue (bureau);Rue (bureau) 2;Rue (bureau) 3;",
    "Ville (bureau);Dép/Région (bureau);Code postal (bureau);Pays/Région (bureau);Rue (domicile);Rue (domicile) 2;",
    "Rue (domicile) 3;Ville (domicile);Dép/Région (domicile);Code postal (domicile);Pays/Région (domicile);",
    "Rue (autre);Rue (autre) 2;Rue (autre) 3;Ville (autre);Dép/Région (autre);Code postal (autre);",
    "Pays/Région (autre);Téléphone de l'assistant(e);Télécopie (bureau);Téléphone (bureau);Téléphone 2 (bureau);",
    "Rappel;Téléphone (voiture);Téléphone société;Télécopie (domicile);Téléphone (domicile);Téléphone 2 (domicile);",
    "RNIS;Tél. mobile;Télécopie (autre);Téléphone (autre);Récepteur de radiomessagerie;Téléphone principal;",
    "Radiotéléphone;Téléphone TDD/TTY;Télex;Adresse de courrier;Type de courrier;",
    "Nom complet de l'adresse de courrier;Adresse de courrier 2;Type de courrier 2;",
    "Nom complet de l'adresse de courrier 2;Adresse de courrier 3;Type de courrier 3;",
    "Nom complet de l'adresse de courrier 3;Anniversaire;Anniversaire de mariage ou fête;Autre boîte postale;",
    "B.P. professionnelle;Boîte postale du domicile;Bureau;Catégories;Compte;Conjoint(e);Critère de diffusion;",
    "Disponibilité Internet;Emplacement;Enfants;Informations facturation;Initiales;Kilométrage;Langue;Mots clés;",
    "Nom de l'assistant(e);Notes;Numéro d’identification d’administration publique;",
    "Numéro d'identification de l'organisation;Page web;Passe-temps;Priorité;Privé;Profession;Recommandé par;",
    "Responsable;Serveur d’annuaire;Sexe;Utilisateur 1;Utilisateur 2;Utilisateur 3;Utilisateur 4",
);

/// The day the files are read.
const TODAY: (u32, u32, u32) = (2026, 12, 25);

/// The file as Outlook writes it: a mark, quotes around everything, a line of nothing at the end.
fn file(rows: &[Vec<&str>]) -> Vec<u8> {
    let line = |cells: &[&str]| format!("{}\r\n", cells.iter().map(|c| format!("\"{}\"", c.replace('"', "\"\""))).collect::<Vec<_>>().join(","));
    let names: Vec<&str> = COLUMNS.split(';').collect();
    assert_eq!(names.len(), 92);
    let rows: String = rows.iter().map(|row| line(row)).collect();
    format!("\u{feff}{}{rows}\r\n", line(&names)).into_bytes()
}

/// A row with these values, the last columns left out when they're empty, as Outlook does.
fn row<'a>(values: &[(&str, &'a str)]) -> Vec<&'a str> {
    let mut cells: Vec<&str> =
        COLUMNS.split(';').map(|column| values.iter().find(|(name, _)| *name == column).map_or("", |(_, value)| value)).collect();
    while cells.last().is_some_and(|cell| cell.is_empty()) {
        cells.pop();
    }
    cells
}

/// One value in each of the ninety-two columns: every one is on the card, in its note with its
/// name, or among the five that say nothing of the person.
#[test]
fn each_of_its_columns_has_a_place() {
    let values: &[&str] = &[
        "M.",
        "Zoé",
        "Marie",
        "Martin",
        "Jr.",
        "Studio Lantern",
        "Image",
        "Monteuse",
        "1 rue du Four",
        "Bâtiment B",
        "2e étage",
        "Nantes",
        "Loire-Atlantique",
        "44000",
        "France",
        "8 quai Vert",
        "Porte 4",
        "Fond de cour",
        "Rezé",
        "Pays de la Loire",
        "44400",
        "France",
        "5 place Haute",
        "Lot 6",
        "Hameau bas",
        "Rennes",
        "Bretagne",
        "35000",
        "France",
        "02 40 00 00 29",
        "02 40 00 00 30",
        "02 40 00 00 31",
        "02 40 00 00 32",
        "02 40 00 00 33",
        "02 40 00 00 34",
        "02 40 00 00 35",
        "02 40 00 00 36",
        "02 40 00 00 37",
        "02 40 00 00 38",
        "02 40 00 00 39",
        "02 40 00 00 40",
        "02 40 00 00 41",
        "02 40 00 00 42",
        "02 40 00 00 43",
        "02 40 00 00 44",
        "02 40 00 00 45",
        "02 40 00 00 46",
        "02 40 00 00 47",
        "zoe@studio.example",
        "SMTP",
        "Zoé Martin (zoe@studio.example)",
        "/o=Studio/ou=Site/cn=Recipients/cn=zmartin",
        "EX",
        "Zoé Martin (zoe.martin@intern.example)",
        "/o=Studio/cn=perdue",
        "EX",
        "Zoé Martin",
        "03/04/80",
        "25/12/01",
        "BP 3",
        "BP 1",
        "BP 2",
        "B12",
        "Amis;Studio",
        "compte-7",
        "Sam",
        "Normale",
        "https://libre.example",
        "Atelier",
        "Léo, Ida",
        "Mensuel",
        "Z.M.M.",
        "12 km",
        "Français",
        "Cinéma",
        "Ana",
        "Une note\n\n",
        "ID-1",
        "ID-2",
        "https://zoe.example",
        "Échecs",
        "Normale",
        "Faux",
        "Cinéaste",
        "Tom",
        "Jun",
        "ldap.example",
        "Non spécifié",
        "u1",
        "u2",
        "u3",
        "u4",
    ];
    let read = csv::read_on(&file(&[values.to_vec()]), Some(TODAY)).unwrap();
    assert_eq!((read.cards.len(), read.unread), (1, 0));
    let card = read.cards.first().unwrap();
    assert_eq!((card.given.as_str(), card.family.as_str(), card.name_extras()), ("Zoé", "Martin", ["Marie", "M.", "Jr."].map(String::from)));
    assert_eq!(
        (card.org.as_str(), card.department.as_str(), card.title.as_str(), card.profession.as_str()),
        ("Studio Lantern", "Image", "Monteuse", "Cinéaste")
    );
    assert_eq!((card.office.as_str(), card.spouse.as_str(), card.assistant.as_str(), card.manager.as_str()), ("B12", "Sam", "Ana", "Jun"));
    let emails: Vec<&str> = card.emails.iter().map(|e| e.value.as_str()).collect();
    assert_eq!(emails, ["zoe@studio.example", "zoe.martin@intern.example"], "Exchange's own name for one is read from its display name");
    assert_eq!(address(card, "work").one_line(), "1 rue du Four, Bâtiment B, 2e étage, BP 1, 44000 Nantes, Loire-Atlantique, France");
    assert_eq!(address(card, "home").one_line(), "8 quai Vert, Porte 4, Fond de cour, BP 2, 44400 Rezé, Pays de la Loire, France");
    assert_eq!(address(card, "").one_line(), "5 place Haute, Lot 6, Hameau bas, BP 3, 35000 Rennes, Bretagne, France");
    assert_eq!(card.phones.len(), 19);
    assert_eq!(numbers(card, "work"), ["02 40 00 00 31", "02 40 00 00 32", "02 40 00 00 35"]);
    assert_eq!((numbers(card, "cell"), numbers(card, "home")), (vec!["02 40 00 00 40"], vec!["02 40 00 00 37", "02 40 00 00 38"]));
    assert_eq!((card.birthday.as_str(), card.anniversary.as_str()), ("1980-04-03", "2001-12-25"));
    assert_eq!(card.categories, ["Amis", "Studio", "Cinéma"]);
    assert_eq!((card.web_pages.len(), card.private), (1, false));
    let mut note: Vec<&str> = card.note.lines().collect();
    assert_eq!(note.remove(0), "Une note", "without the empty lines Outlook ends it with");
    note.sort_unstable();
    assert_eq!(
        note,
        [
            "Adresse de courrier 3: /o=Studio/cn=perdue",
            "Emplacement: Atelier",
            "Enfants: Léo, Ida",
            "Informations facturation: Mensuel",
            "Kilométrage: 12 km",
            "Langue: Français",
            "Passe-temps: Échecs",
            "Recommandé par: Tom",
            "Utilisateur 1: u1",
            "Utilisateur 2: u2",
            "Utilisateur 3: u3",
            "Utilisateur 4: u4",
        ]
    );
    assert_eq!(
        read.ignored,
        [
            "Compte",
            "Disponibilité Internet",
            "Numéro d’identification d’administration publique",
            "Numéro d'identification de l'organisation",
            "Serveur d’annuaire",
        ]
    );
}

/// What Outlook fills in for everyone says nothing: no note, and no column said to be left out,
/// in French and in English; what someone chose there is noted.
#[test]
fn what_outlook_always_writes_is_passed_over() {
    let usual = row(&[
        ("Prénom", "Zoé"),
        ("Nom", "Martin"),
        ("Adresse de courrier", "zoe@studio.example"),
        ("Type de courrier", "SMTP"),
        ("Nom complet de l'adresse de courrier", "zoe@studio.example"),
        ("Critère de diffusion", "Normale"),
        ("Initiales", "Z.M."),
        ("Priorité", "Normale"),
        ("Privé", "Faux"),
        ("Sexe", "Non spécifié"),
    ]);
    assert_eq!(usual.len(), 88, "a line is shorter than the first one");
    let english = "First Name,Last Name,E-mail Address,E-mail Type,E-mail Display Name,E-mail 2 Type,Gender,Initials,Priority,Private,Sensitivity\r\n\
Zoé,Martin,zoe@studio.example,SMTP,\"Martin, Zoé (zoe@studio.example)\",SMTP,Unspecified,Z.M.,Normal,False,Normal\r\n";
    for bytes in [file(&[usual]), english.as_bytes().to_vec()] {
        let read = csv::read(&bytes).unwrap();
        assert_eq!((read.cards.len(), read.unread, read.ignored.len()), (1, 0, 0), "{:?}", read.ignored);
        let card = read.cards.first().unwrap();
        assert_eq!((card.note.as_str(), card.nickname.as_str(), card.private), ("", "", false));
        assert_eq!(card.emails.first().map(|e| e.value.as_str()), Some("zoe@studio.example"));
    }
    let chosen = row(&[
        ("Prénom", "Zoé"),
        ("Nom", "Martin"),
        ("Adresse de courrier", "zoe@studio.example"),
        ("Nom complet de l'adresse de courrier", "Accueil"),
        ("Critère de diffusion", "Personnel"),
        ("Initiales", "ZZ"),
        ("Priorité", "Haute"),
        ("Sexe", "Féminin"),
    ]);
    let read = csv::read(&file(&[chosen])).unwrap();
    let mut note: Vec<&str> = read.cards.first().unwrap().note.lines().collect();
    note.sort_unstable();
    assert_eq!(
        note,
        ["Critère de diffusion: Personnel", "Initiales: ZZ", "Nom complet de l'adresse de courrier: Accueil", "Priorité: Haute", "Sexe: Féminin"]
    );
}

/// A note reads back as it's written, whatever ends it: its own blanks, or those of a value put
/// in it.
#[test]
fn a_note_ends_with_its_last_word() {
    for text in ["First Name,Notes\r\nZoé,\"Une note \n \n\"\r\n", "First Name,Notes,Birthday\r\nZoé,Une note,\"? \"\r\n"] {
        let card = csv::read(text.as_bytes()).unwrap().cards.remove(0);
        assert!(card.note.starts_with("Une note") && card.note == card.note.trim_end(), "{:?}", card.note);
        assert_eq!(csv::read(csv::write(std::slice::from_ref(&card)).as_bytes()).unwrap().cards, [card]);
    }
}

/// A year of two digits is the last one that isn't to come, once the order is known; without it,
/// or without today's date, it's noted.
#[test]
fn a_year_of_two_digits_is_the_last_one() {
    let read = |text: &str, today| {
        let card = csv::read_on(text.as_bytes(), today).unwrap().cards.remove(0);
        if card.birthday.is_empty() { card.note } else { card.birthday }
    };
    let french = |date: &str| format!("Prénom;Anniversaire\r\nZoé;{date}\r\n");
    for (date, day) in
        [("03/04/80", "1980-04-03"), ("25/12/26", "2026-12-25"), ("26/12/26", "1926-12-26"), ("1/2/03", "2003-02-01"), ("29/02/00", "2000-02-29")]
    {
        assert_eq!(read(&french(date), Some(TODAY)), day);
        assert_eq!(read(&french(date), None), format!("Anniversaire: {date}"));
    }
    for bad in ["31/02/80", "25/13/80", "80/04/03", "0/4/80"] {
        assert_eq!(read(&french(bad), Some(TODAY)), format!("Anniversaire: {bad}"));
    }
    let english = |dates: &[&str]| format!("First Name,Birthday\r\n{}", dates.iter().map(|d| format!("Zoé,{d}\r\n")).collect::<String>());
    assert_eq!(read(&english(&["03/04/80"]), Some(TODAY)), "Birthday: 03/04/80");
    assert_eq!(read(&english(&["03/04/80", "12/25/03"]), Some(TODAY)), "1980-03-04", "the file says the month comes first");
    assert_eq!(read(&english(&["03/04/80", "25/12/99"]), Some(TODAY)), "1980-04-03");
    assert_eq!(read(&english(&["03/04/80", "25/12/03"]), Some(TODAY)), "Birthday: 03/04/80", "which may be the year first");
}
