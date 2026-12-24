// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Outlook, Google Contacts and Thunderbird column names, folded to one alphabet.

use super::super::{MAX_CARD_ADDRESSES, MAX_CARD_EMAILS, MAX_CARD_LINKS, MAX_CARD_PHONES};
use super::text;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Target {
    Email,
    Phone,
    Web,
    Address,
}

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Fixed(&'static str),
    Label(Target, usize),
}

#[derive(Clone, Copy)]
pub(super) enum Part {
    Street,
    Street2,
    City,
    Region,
    Postcode,
    Country,
    Formatted,
}

#[derive(Clone, Copy)]
pub(super) enum Binding {
    DisplayName,
    Given,
    Additional,
    Family,
    Prefix,
    Suffix,
    Org,
    Department,
    Title,
    Profession,
    Office,
    Manager,
    Assistant,
    Nickname,
    Spouse,
    Note,
    Categories,
    Birthday,
    Anniversary,
    Email(usize, Kind),
    Phone(usize, Kind),
    Web(usize, Kind),
    Label(Target, usize),
    Address(usize, Kind, Part),
}

pub(super) struct Column {
    pub(super) name: String,
    pub(super) binding: Binding,
}

/// A header folded as the task requires: case, accents, spaces and punctuation do not matter.
fn normalized(header: &str) -> String {
    crate::search::fold_word(header).chars().filter(|c| c.is_alphanumeric()).collect()
}

/// The simple fields shared by the three families, including Outlook's French headers.
fn simple(name: &str) -> Option<Binding> {
    use Binding::*;
    Some(match name {
        "name" | "displayname" | "fullname" | "fileas" | "nomcomplet" | "nomaffiche" => DisplayName,
        "firstname" | "givenname" | "prenom" => Given,
        "middlename" | "additionalname" | "secondname" | "deuxiemeprenom" | "autresprenoms" => Additional,
        "lastname" | "familyname" | "surname" | "nom" | "nomdefamille" => Family,
        "nameprefix" | "prefix" | "prefixe" => Prefix,
        "namesuffix" | "suffix" | "suffixe" => Suffix,
        "company" | "companyname" | "organization" | "organisation" | "organizationname" | "organisationname" | "employer" | "societe"
        | "nomdelasociete" => Org,
        "department" | "departmentname" | "service" => Department,
        "jobtitle" | "title" | "titre" | "fonction" | "position" => Title,
        "profession" | "role" | "metier" => Profession,
        "office" | "officelocation" | "bureau" => Office,
        "manager" | "managersname" | "responsable" => Manager,
        "assistant" | "assistantsname" | "assistante" | "nomdelassistante" => Assistant,
        "nickname" | "surnom" | "initials" => Nickname,
        "spouse" | "conjoint" | "conjointe" | "nomduconjoint" => Spouse,
        "note" | "notes" | "comments" | "commentaires" | "remarques" => Note,
        "category" | "categories" | "keywords" | "labels" | "groupmembership" | "categorie" | "categoriesdivers" => Categories,
        "birthday" | "birthdate" | "datedenaissance" | "anniversaire" => Birthday,
        "anniversary" | "weddinganniversary" | "anniversairedremariage" => Anniversary,
        _ => return None,
    })
}

/// E-mail addresses, numbers and web pages whose kind is in the column name.
fn typed(name: &str) -> Option<Binding> {
    use Binding::*;
    use Kind::Fixed;
    Some(match name {
        "email" | "emailaddress" | "email1address" | "primaryemail" | "adressedemessagerie" | "adressemail" | "courriel" => Email(0, Fixed("")),
        "email2address" | "secondaryemail" | "adressedemessagerie2" | "adressemessagerie2" => Email(1, Fixed("")),
        "email3address" | "adressedemessagerie3" | "adressemessagerie3" => Email(2, Fixed("")),
        "workemail" | "businessemail" | "adressemessagerieprofessionnelle" => Email(3, Fixed("work")),
        "homeemail" | "personalemail" | "adressemessageriepersonnelle" => Email(4, Fixed("home")),
        "homephone" | "homephone1" | "tldomicile" | "teldomicile" | "telephonedomicile" => Phone(0, Fixed("home")),
        "homephone2" | "tldomicile2" | "teldomicile2" => Phone(1, Fixed("home")),
        "businessphone" | "workphone" | "businessphone1" | "tlprofessionnel" | "telprofessionnel" | "telephoneprofessionnel" => {
            Phone(2, Fixed("work"))
        }
        "businessphone2" | "workphone2" | "tlprofessionnel2" | "telprofessionnel2" => Phone(3, Fixed("work")),
        "mobilephone" | "mobilenumber" | "cellphone" | "tlmobile" | "telmobile" | "telephonemobile" | "portable" => Phone(4, Fixed("cell")),
        "mobilephone2" | "tlmobile2" | "telmobile2" => Phone(5, Fixed("cell")),
        "homefax" | "faxnumber" | "telecopie" => Phone(6, Fixed("fax")),
        "businessfax" | "workfax" => Phone(7, Fixed("fax")),
        "pager" | "pagernumber" | "teleavertisseur" => Phone(8, Fixed("pager")),
        "otherphone" | "othernumber" | "autretelephone" => Phone(9, Fixed("")),
        "otherphone2" | "othernumber2" => Phone(10, Fixed("")),
        "assistantphone" | "assistantsphone" => Phone(11, Fixed("work")),
        "callback" | "carphone" | "companymainphone" | "primaryphone" | "radiotelephone" => Phone(12, Fixed("other")),
        "webpage" | "website" | "url" | "pageweb" | "siteweb" | "homepage" | "webpage1" => Web(0, Fixed("")),
        "webpage2" | "website2" | "url2" | "pageweb2" => Web(1, Fixed("")),
        "businesswebpage" | "workwebpage" => Web(2, Fixed("work")),
        "personalwebpage" | "homewebpage" => Web(3, Fixed("home")),
        _ => return None,
    })
}

/// Outlook's and Thunderbird's named postal addresses.
fn postal(name: &str) -> Option<Binding> {
    use Binding::Address;
    use Kind::Fixed;
    use Part::*;
    let (slot, kind) = if name.starts_with("business") || name.starts_with("work") {
        (0, Fixed("work"))
    } else if name.starts_with("home") {
        (1, Fixed("home"))
    } else if name.starts_with("other") {
        (2, Fixed("other"))
    } else {
        match name {
            "rueprofessionnelle" | "adressepostaleprofessionnelle" => (0, Fixed("work")),
            "villeprofessionnelle" => return Some(Address(0, Fixed("work"), City)),
            "etatprofessionnel" | "regionprofessionnelle" => return Some(Address(0, Fixed("work"), Region)),
            "codepostalprofessionnel" => return Some(Address(0, Fixed("work"), Postcode)),
            "paysprofessionnel" | "paysregionprofessionnel" => return Some(Address(0, Fixed("work"), Country)),
            "ruedomicile" | "adressedomicile" => (1, Fixed("home")),
            "villedomicile" => return Some(Address(1, Fixed("home"), City)),
            "codepostal" => return Some(Address(1, Fixed("home"), Postcode)),
            "pays" => return Some(Address(1, Fixed("home"), Country)),
            _ => return None,
        }
    };
    let rest = name
        .strip_prefix("business")
        .or_else(|| name.strip_prefix("work"))
        .or_else(|| name.strip_prefix("home"))
        .or_else(|| name.strip_prefix("other"))
        .or_else(|| name.strip_prefix("rueprofessionnelle"))
        .or_else(|| name.strip_prefix("adressepostaleprofessionnelle"))
        .or_else(|| name.strip_prefix("ruedomicile"))
        .or_else(|| name.strip_prefix("adressedomicile"))
        .unwrap_or(name);
    let part = match rest {
        "street" | "street1" | "address" | "address1" | "" => Street,
        "street2" | "address2" => Street2,
        "street3" | "address3" => Street2,
        "city" => City,
        "state" | "region" => Region,
        "postalcode" | "zip" | "zipcode" => Postcode,
        "country" => Country,
        _ => return None,
    };
    Some(Address(slot, kind, part))
}

/// Split a folded numbered Google name (`email1value`) into its zero-based slot and suffix.
fn numbered<'a>(name: &'a str, prefix: &str) -> Option<(usize, &'a str)> {
    let rest = name.strip_prefix(prefix)?;
    let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    let (number, suffix) = rest.split_at_checked(digits)?;
    if number.is_empty() {
        return None;
    }
    let slot = number.parse::<usize>().ok()?.checked_sub(1)?;
    Some((slot, suffix))
}

fn value(target: Target, slot: usize, kind: Kind) -> Binding {
    match target {
        Target::Email => Binding::Email(slot, kind),
        Target::Phone => Binding::Phone(slot, kind),
        Target::Web => Binding::Web(slot, kind),
        Target::Address => Binding::Address(slot, kind, Part::Formatted),
    }
}

/// Google's numbered values and labels, and its numbered postal addresses and organization.
fn google(name: &str) -> Option<Binding> {
    for (prefix, target, max) in [
        ("email", Target::Email, MAX_CARD_EMAILS),
        ("phone", Target::Phone, MAX_CARD_PHONES),
        ("website", Target::Web, MAX_CARD_LINKS),
        ("webpage", Target::Web, MAX_CARD_LINKS),
    ] {
        if let Some((slot, suffix)) = numbered(name, prefix) {
            if slot >= max {
                return None;
            }
            return match suffix {
                "value" => Some(value(target, slot, Kind::Label(target, slot))),
                "label" | "type" => Some(Binding::Label(target, slot)),
                "" if target == Target::Web => Some(value(target, slot, Kind::Fixed(""))),
                _ => None,
            };
        }
    }
    if let Some((slot, suffix)) = numbered(name, "address") {
        if slot >= MAX_CARD_ADDRESSES {
            return None;
        }
        let kind = Kind::Label(Target::Address, slot);
        return match suffix {
            "label" | "type" => Some(Binding::Label(Target::Address, slot)),
            "formatted" => Some(Binding::Address(slot, kind, Part::Formatted)),
            "street" => Some(Binding::Address(slot, kind, Part::Street)),
            "street2" | "extendedaddress" | "pobox" => Some(Binding::Address(slot, kind, Part::Street2)),
            "city" => Some(Binding::Address(slot, kind, Part::City)),
            "region" | "state" => Some(Binding::Address(slot, kind, Part::Region)),
            "postalcode" | "zip" | "zipcode" => Some(Binding::Address(slot, kind, Part::Postcode)),
            "country" => Some(Binding::Address(slot, kind, Part::Country)),
            _ => None,
        };
    }
    if let Some((0, suffix)) = numbered(name, "organization") {
        return match suffix {
            "name" => Some(Binding::Org),
            "department" => Some(Binding::Department),
            "title" => Some(Binding::Title),
            _ => None,
        };
    }
    None
}

fn binding(header: &str) -> Option<Binding> {
    let name = normalized(header);
    simple(&name).or_else(|| typed(&name)).or_else(|| postal(&name)).or_else(|| google(&name))
}

/// How many headers are recognized, used to choose among comma, semicolon and tab.
pub(super) fn recognized(header: &[String]) -> usize {
    header.iter().filter(|name| binding(name).is_some()).count()
}

/// Align recognized bindings with the header, keeping the original name for notes and notices.
pub(super) fn columns(header: &[String]) -> Vec<Option<Column>> {
    header.iter().map(|name| binding(name).map(|binding| Column { name: text::clean(text::unprotect(name), false), binding })).collect()
}
