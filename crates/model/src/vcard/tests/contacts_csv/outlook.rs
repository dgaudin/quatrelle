// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Outlook's own exports, in French and in English: every column at its place.

use super::*;

/// The first line of a French Outlook's export, as people show theirs, and someone made up.
const FRENCH: &str = concat!(
    r#""Titre","Prénom","Deuxième prénom","Nom","Suffixe","Société","Service","Titre","#,
    r#""Rue (bureau)","Rue (bureau) 2","Rue (bureau) 3","Ville (bureau)","Dép/Région (bureau)","Code postal (bureau)","Pays/Région (bureau)","#,
    r#""Rue (domicile)","Rue (domicile) 2","Rue (domicile) 3","Ville (domicile)","Dép/Région (domicile)","Code postal (domicile)","Pays/Région (domicile)","#,
    r#""Téléphone de l'assistant(e)","Télécopie (bureau)","Téléphone (bureau)","Téléphone 2 (bureau)","Téléphone (voiture)","Téléphone société","#,
    r#""Téléphone (domicile)","Tél. mobile","Téléphone (autre)","Adresse de messagerie","Type de messagerie","#,
    r#""Nom complet de l'adresse de messagerie","Adresse de messagerie 2","Anniversaire","Anniversaire de mariage ou fête","Bureau","#,
    r#""Catégories","Conjoint(e)","Initiales","Nom de l'assistant(e)","Notes","Page Web","Responsable""#,
    "\r\n",
    r#""M.","Zoé","","Martin","","Studio","Image","Monteuse","#,
    r#""3 rue du Four","Bâtiment B","2e étage","Nantes","Loire-Atlantique","44000","France","#,
    r#""8 quai Vert","","","Rezé","","44400","France","#,
    r#""","02 40 00 00 01","02 40 00 00 02","02 40 00 00 03","","02 40 00 00 04","#,
    r#""02 40 00 00 05","06 00 00 00 06","02 40 00 00 07","zoe@studio.example","SMTP","#,
    r#""Zoé Martin (zoe@studio.example)","z@maison.example","1980-04-03","2001-07-14","B12","#,
    r#""Amis","Sam","Z.M.","Ana","Note","https://studio.example","Jun""#,
    "\r\n",
);

pub(super) fn first(text: &str) -> Card {
    csv::read(text.as_bytes()).unwrap().cards.into_iter().next().unwrap()
}

/// The numbers of a kind, in the card's order.
pub(super) fn numbers<'a>(card: &'a Card, kind: &str) -> Vec<&'a str> {
    card.phones.iter().filter(|p| p.kind == kind).map(|p| p.value.as_str()).collect()
}

pub(super) fn address<'a>(card: &'a Card, kind: &str) -> &'a PostalAddress {
    card.addresses.iter().find(|a| a.kind == kind).unwrap()
}

#[test]
fn a_french_export_has_its_addresses_and_numbers() {
    let card = first(FRENCH);
    assert_eq!((card.given.as_str(), card.family.as_str(), card.org.as_str(), card.department.as_str()), ("Zoé", "Martin", "Studio", "Image"));
    assert_eq!(card.addresses.len(), 2, "{:?}", card.addresses);
    assert_eq!(address(&card, "work").one_line(), "3 rue du Four, Bâtiment B, 2e étage, 44000 Nantes, Loire-Atlantique, France");
    assert_eq!(address(&card, "home").one_line(), "8 quai Vert, 44400 Rezé, France");
    assert_eq!(numbers(&card, "work"), ["02 40 00 00 02", "02 40 00 00 03", "02 40 00 00 04"], "the company's own after theirs");
    assert_eq!(numbers(&card, "home"), ["02 40 00 00 05"]);
    assert_eq!(numbers(&card, "cell"), ["06 00 00 00 06"]);
    assert_eq!(numbers(&card, "fax"), ["02 40 00 00 01"]);
    assert_eq!(card.phones.len(), 7, "{:?}", card.phones);
    assert_eq!(card.emails.iter().map(|e| e.value.as_str()).collect::<Vec<_>>(), ["zoe@studio.example", "z@maison.example"]);
    assert_eq!((card.birthday.as_str(), card.anniversary.as_str()), ("1980-04-03", "2001-07-14"));
    assert_eq!((card.office.as_str(), card.spouse.as_str(), card.assistant.as_str(), card.manager.as_str()), ("B12", "Sam", "Ana", "Jun"));
    assert!(csv::read(FRENCH.as_bytes()).unwrap().ignored.is_empty());
    assert_eq!((card.note.as_str(), card.categories.join(",")), ("Note", "Amis".into()));
}

/// The other columns an export has: the other address, the boxes, the other faxes and numbers,
/// and what is private.
#[test]
fn the_other_french_and_english_columns_are_known() {
    let french = "Prénom;Rue (autre) 3;Rue (autre);Rue (autre) 2;Ville (autre);Dép/Région (autre);Code postal (autre);Pays/Région (autre);\
Télécopie (domicile);Téléphone 2 (domicile);Télécopie (autre);Récepteur de radiomessagerie;B.P. professionnelle;Boîte postale du domicile;\
Autre boîte postale;Privé;Mots clés\r\n\
Zoé;L3;L1;L2;Nantes;44;44000;France;1;2;3;4;BP 12;40001;CS 7;Vrai;Amis\r\n";
    let english = "First Name,Other Street 3,Other Street,Other Street 2,Other City,Other State,Other Postal Code,Other Country/Region,\
Home Fax,Home Phone 2,Other Fax,Pager,Business Address PO Box,Home Address PO Box,Other Address PO Box,Private,Keywords\r\n\
Zoé,L3,L1,L2,Nantes,44,44000,France,1,2,3,4,BP 12,40001,CS 7,True,Amis\r\n";
    for text in [french, english] {
        let read = csv::read(text.as_bytes()).unwrap();
        assert!(read.ignored.is_empty(), "{:?}", read.ignored);
        let card = read.cards.first().unwrap();
        assert_eq!(address(card, "").street, "L1\nL2\nL3\nCS 7", "the lines follow each other, whatever the columns' order");
        assert_eq!(address(card, "").country, "France");
        assert_eq!((address(card, "work").street.as_str(), address(card, "home").street.as_str()), ("BP 12", "PO Box 40001"));
        assert_eq!((numbers(card, "fax"), numbers(card, "home"), numbers(card, "pager")), (vec!["1", "3"], vec!["2"], vec!["4"]));
        assert!(card.private);
        assert_eq!(card.categories, ["Amis"]);
        // And it comes back from the file we write.
        assert_eq!(first(&csv::write(std::slice::from_ref(card))), *card);
    }
    assert!(first("First Name,Sensitivity\r\nZoé,Private\r\n").private);
    assert!(first("Prénom;Critère de diffusion\r\nZoé;Privé\r\n").private);
    assert!(!first("First Name,Sensitivity,Private\r\nZoé,Normal,False\r\n").private);
}

/// A list made by hand names its columns in one word: a number is one, whatever it's called.
#[test]
fn a_number_named_in_one_word_is_one() {
    for (name, kind) in [
        ("Phone", ""),
        ("Phone Number", ""),
        ("Telephone", ""),
        ("Téléphone", ""),
        ("Tél.", ""),
        ("Numéro de téléphone", ""),
        ("Mobile", "cell"),
        ("Cell", "cell"),
        ("Fax", "fax"),
    ] {
        let read = csv::read(format!("Name;{name}\r\nZoé;02 40 00 00 01\r\n").as_bytes()).unwrap();
        assert!(read.ignored.is_empty(), "{name}: {:?}", read.ignored);
        assert_eq!(numbers(read.cards.first().unwrap(), kind), ["02 40 00 00 01"], "{name}");
    }
    let card = first("Nom complet;Téléphone;Mobile;Téléphone (bureau)\r\nZoé;1;2;3\r\n");
    assert_eq!((numbers(&card, ""), numbers(&card, "cell"), numbers(&card, "work")), (vec!["1"], vec!["2"], vec!["3"]));
}

/// Outlook's `Title` is `Dr.` where the job has a column of its own, and the job in a file that
/// has no other.
#[test]
fn a_title_is_before_the_name_when_the_job_has_its_column() {
    let title = |text: &str| {
        let card = first(text);
        let [_, prefix, _] = card.name_extras();
        (prefix, card.title)
    };
    let said = |prefix: &str, job: &str| (prefix.to_string(), job.to_string());
    assert_eq!(title(FRENCH), said("M.", "Monteuse"));
    assert_eq!(title("Title,First Name,Last Name,Job Title\r\nDr.,Sam,Okafor,Editor\r\n"), said("Dr.", "Editor"));
    assert_eq!(title("Title,First Name,Last Name,Job Title\r\nDr.,Sam,Okafor,\r\n"), said("Dr.", ""), "an empty job leaves it before the name");
    assert_eq!(title("Titre;Prénom;Nom;Fonction\r\nM.;Sam;Okafor;Monteur\r\n"), said("M.", "Monteur"));
    assert_eq!(title("First Name,Title\r\nSam,Editor\r\n"), said("", "Editor"));
    let mut card = Card { given: "Sam".into(), title: "Editor".into(), ..Default::default() };
    card.set_name_extras("", "Dr.", "Jr.");
    let text = csv::write(std::slice::from_ref(&card));
    assert!(text.contains(",Title,Suffix,") && text.contains(",Job Title,"), "under the names Outlook reads: {text}");
    assert_eq!(first(&text), card);
}

/// Outlook fills the initials in for everyone: nobody's nickname is `S.O.`, and there's nothing to
/// say of it.
#[test]
fn initials_are_no_nickname() {
    for text in ["First Name,Last Name,Initials\r\nSam,Okafor,S.O.\r\n", "Prénom;Nom;Initiales\r\nSam;Okafor;S.O.\r\n"] {
        let read = csv::read(text.as_bytes()).unwrap();
        assert_eq!(read.cards.first().map(|c| c.nickname.as_str()), Some(""));
        assert_eq!((read.ignored.len(), read.cards.first().map(|c| c.note.as_str())), (0, Some("")), "{:?}", read.ignored);
    }
    assert_eq!(first("First Name,Nickname,Initials\r\nSam,Sammy,S.O.\r\n").nickname, "Sammy");
}
