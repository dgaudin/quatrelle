// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Outlook's column names in English and in French, and Thunderbird's, which are close to them.
//! Every name is [folded](super::normalized) first: `Dép/Région (bureau)` is `depregionbureau`.

use super::super::super::MAX_CARD_EMAILS;
use super::{Binding, Kind, Part, Target};

/// The fields written once, whatever the program.
pub(super) fn simple(name: &str) -> Option<Binding> {
    use Binding::*;
    Some(match name {
        "name" | "displayname" | "fullname" | "nomcomplet" | "nomaffiche" => DisplayName,
        "fileas" => FileAs,
        "firstname" | "givenname" | "prenom" => Given,
        "middlename" | "additionalname" | "secondname" | "deuxiemeprenom" | "autresprenoms" => Additional,
        "lastname" | "familyname" | "surname" | "nom" | "nomdefamille" => Family,
        "nameprefix" | "prefix" | "prefixe" => Prefix,
        "namesuffix" | "suffix" | "suffixe" => Suffix,
        "company" | "companyname" | "organization" | "organisation" | "organizationname" | "organisationname" | "employer" | "societe"
        | "nomdelasociete" => Org,
        "department" | "departmentname" | "organizationdepartment" | "service" => Department,
        "jobtitle" | "organizationtitle" | "fonction" | "position" => Title,
        "title" | "titre" => AnyTitle,
        "profession" | "role" | "metier" => Profession,
        "office" | "officelocation" | "bureau" => Office,
        "manager" | "managersname" | "responsable" | "nomduresponsable" => Manager,
        "assistant" | "assistantsname" | "assistante" | "nomdelassistante" | "nomdelassistant" => Assistant,
        "nickname" | "surnom" => Nickname,
        // (Outlook fills them in for everyone: nobody is called by them.)
        "initials" | "initiales" => Initials,
        "spouse" | "conjoint" | "conjointe" | "nomduconjoint" => Spouse,
        "note" | "notes" | "comments" | "commentaires" | "remarques" => Note,
        "category" | "categories" | "keywords" | "categorie" | "categoriesdivers" | "motscles" => Categories,
        "labels" | "groupmembership" => Labels,
        "birthday" | "birthdate" | "datedenaissance" | "anniversaire" => Birthday,
        "anniversary" | "weddinganniversary" | "anniversairedemariage" | "anniversairedemariageoufete" => Anniversary,
        "private" | "prive" => Private,
        "sensitivity" | "criteredediffusion" => Sensitivity,
        // What a card has no field for is noted; not what Outlook writes for everyone.
        "priority" | "priorite" => Noted(&["normal", "normale"]),
        "gender" | "sexe" => Noted(&["unspecified", "nonspecifie"]),
        "children"
        | "enfants"
        | "hobby"
        | "hobbies"
        | "passetemps"
        | "loisirs"
        | "location"
        | "emplacement"
        | "language"
        | "langue"
        | "referredby"
        | "recommandepar"
        | "billinginformation"
        | "informationsfacturation"
        | "informationsdefacturation"
        | "mileage"
        | "kilometrage"
        | "user1"
        | "user2"
        | "user3"
        | "user4"
        | "utilisateur1"
        | "utilisateur2"
        | "utilisateur3"
        | "utilisateur4" => Noted(&[]),
        _ => return None,
    })
}

/// Whether a date's column is one of the French names above.
pub(super) fn french_date(name: &str) -> bool {
    matches!(name, "datedenaissance" | "anniversaire" | "anniversairedemariage" | "anniversairedemariageoufete")
}

/// E-mail addresses, numbers and web pages whose kind is in the column name.
pub(super) fn typed(name: &str) -> Option<Binding> {
    use Binding::*;
    use Kind::Fixed;
    Some(match name {
        // (`Adresse de courrier` as classic Outlook writes it, `Adresse de messagerie` as others do.)
        "email" | "emailaddress" | "email1address" | "primaryemail" | "adressedecourrier" | "adressedemessagerie" | "adressemail" | "courriel" => {
            Email(0, Fixed(""))
        }
        "email2address" | "secondaryemail" | "adressedecourrier2" | "adressedemessagerie2" | "adressemessagerie2" => Email(1, Fixed("")),
        "email3address" | "adressedecourrier3" | "adressedemessagerie3" | "adressemessagerie3" => Email(2, Fixed("")),
        // `SMTP` or `EX`: which it is shows in the address.
        "emailtype" | "typedecourrier" | "typedemessagerie" => Label(Target::Email, 0),
        "typedecourrier2" | "typedemessagerie2" => Label(Target::Email, 1),
        "typedecourrier3" | "typedemessagerie3" => Label(Target::Email, 2),
        "emaildisplayname" | "nomcompletdeladressedecourrier" | "nomcompletdeladressedemessagerie" => EmailName(0),
        "email2displayname" | "nomcompletdeladressedecourrier2" | "nomcompletdeladressedemessagerie2" => EmailName(1),
        "email3displayname" | "nomcompletdeladressedecourrier3" | "nomcompletdeladressedemessagerie3" => EmailName(2),
        "workemail" | "businessemail" | "adressemessagerieprofessionnelle" => Email(MAX_CARD_EMAILS, Fixed("work")),
        "homeemail" | "personalemail" | "adressemessageriepersonnelle" => Email(MAX_CARD_EMAILS + 1, Fixed("home")),
        // Each column a place of its own, in the order the card has them.
        "homephone" | "homephone1" | "tldomicile" => Phone(0, Fixed("home")),
        "homephone2" | "tldomicile2" => Phone(1, Fixed("home")),
        "businessphone" | "workphone" | "businessphone1" | "tlprofessionnel" => Phone(2, Fixed("work")),
        "businessphone2" | "workphone2" | "tlprofessionnel2" => Phone(3, Fixed("work")),
        "companymainphone" | "telephonesociete" | "telephonedelasociete" => Phone(4, Fixed("work")),
        "mobilephone" | "mobilenumber" | "mobile" | "cellphone" | "cell" | "tlmobile" | "telmobile" | "telephonemobile" | "portable"
        | "telephoneportable" => Phone(5, Fixed("cell")),
        "mobilephone2" | "tlmobile2" | "telmobile2" => Phone(6, Fixed("cell")),
        "businessfax" | "workfax" | "faxnumber" | "fax" | "telecopie" => Phone(7, Fixed("fax")),
        "homefax" => Phone(8, Fixed("fax")),
        "otherfax" => Phone(9, Fixed("fax")),
        "pager" | "pagernumber" | "teleavertisseur" | "recepteurderadiomessagerie" | "radiomessagerie" => Phone(10, Fixed("pager")),
        // Those a card has no kind for are other numbers, as when Exchange gives them.
        "otherphone" | "othernumber" | "autretelephone" => Phone(11, Fixed("")),
        "otherphone2" | "othernumber2" => Phone(12, Fixed("")),
        // (`Phone` alone is what a list made by hand calls it.)
        "primaryphone" | "telephoneprincipal" | "phone" | "phonenumber" | "telephone" | "telephonenumber" | "tel" | "numerodetelephone" => {
            Phone(13, Fixed(""))
        }
        "callback" | "rappel" => Phone(14, Fixed("")),
        "carphone" | "telephonevoiture" => Phone(15, Fixed("")),
        "radiophone" | "radiotelephone" => Phone(16, Fixed("")),
        "ttytddphone" | "telephonetddtty" | "telephonettytdd" => Phone(17, Fixed("")),
        "telex" => Phone(18, Fixed("")),
        "isdn" | "rnis" => Phone(19, Fixed("")),
        "assistantphone" | "assistantsphone" | "telephonedelassistante" | "telephonedelassistant" => Phone(20, Fixed("")),
        "webpage" | "website" | "url" | "pageweb" | "siteweb" | "homepage" | "webpage1" => Web(0, Fixed("")),
        "webpage2" | "website2" | "url2" | "pageweb2" => Web(1, Fixed("")),
        "businesswebpage" | "workwebpage" => Web(2, Fixed("work")),
        "personalwebpage" | "homewebpage" => Web(3, Fixed("home")),
        _ => return None,
    })
}

/// The three places an address or a number is of: its slot among the addresses, and its kind.
const WORK: (usize, &str) = (0, "work");
const HOME: (usize, &str) = (1, "home");
/// (The other address has no kind, as on the contact form and from Exchange.)
const OTHER: (usize, &str) = (2, "");

fn address((slot, kind): (usize, &'static str), part: Part) -> Option<Binding> {
    Some(Binding::Address(slot, Kind::Fixed(kind), part))
}

/// The parts of a postal address, in English: `Business Street 2`, `Home Address PO Box`.
pub(super) fn postal(name: &str) -> Option<Binding> {
    let places = [("business", WORK), ("work", WORK), ("home", HOME), ("other", OTHER)];
    let (rest, place) = places.iter().find_map(|(word, place)| name.strip_prefix(word).map(|rest| (rest, *place)))?;
    let part = match rest {
        "street" | "street1" => Part::Street(0),
        "street2" => Part::Street(1),
        "street3" => Part::Street(2),
        // Thunderbird's street; Google has the whole address there, beside the street's columns.
        "address" | "address1" => Part::Address(0),
        "address2" => Part::Address(1),
        "address3" => Part::Address(2),
        "addresspobox" | "pobox" => Part::PoBox,
        "city" => Part::City,
        "state" | "region" => Part::Region,
        "postalcode" | "zip" | "zipcode" => Part::Postcode,
        "country" | "countryregion" => Part::Country,
        _ => return None,
    };
    address(place, part)
}

/// Outlook's French names give the place last, in brackets, and the number before or after it:
/// `Rue (bureau) 2`, `Téléphone 2 (bureau)`, `Dép/Région (domicile)`.
pub(super) fn french(name: &str) -> Option<Binding> {
    match name {
        "autreboitepostale" => return address(OTHER, Part::PoBox),
        "ville" => return address(HOME, Part::City),
        "codepostal" => return address(HOME, Part::Postcode),
        "pays" | "paysregion" => return address(HOME, Part::Country),
        _ => {}
    }
    let nth = match name.chars().filter(char::is_ascii_digit).collect::<String>().as_str() {
        "" | "1" => 0,
        "2" => 1,
        "3" => 2,
        _ => return None,
    };
    let words: String = name.chars().filter(|c| !c.is_ascii_digit()).collect();
    let places = [
        ("bureau", WORK),
        ("professionnelle", WORK),
        ("professionnel", WORK),
        ("dudomicile", HOME),
        ("domicile", HOME),
        ("personnelle", HOME),
        ("personnel", HOME),
        ("autre", OTHER),
    ];
    let (what, place) = places.iter().find_map(|(word, place)| words.strip_suffix(word).map(|what| (what, *place)))?;
    let part = match what {
        "rue" => Part::Street(nth),
        "adresse" | "adressepostale" => Part::Address(nth),
        "telephone" | "tel" | "telecopie" => return number(what == "telecopie", place, nth),
        _ if nth > 0 => return None,
        "bp" | "boitepostale" => Part::PoBox,
        "ville" => Part::City,
        "depregion" | "departement" | "region" | "etat" => Part::Region,
        "codepostal" => Part::Postcode,
        "paysregion" | "pays" => Part::Country,
        _ => return None,
    };
    address(place, part)
}

/// A French column's number: the same places as the English ones.
fn number(fax: bool, place: (usize, &'static str), nth: u8) -> Option<Binding> {
    let name = match (fax, place, nth) {
        (true, WORK, 0) => "businessfax",
        (true, HOME, 0) => "homefax",
        (true, OTHER, 0) => "otherfax",
        (false, WORK, 0) => "businessphone",
        (false, WORK, 1) => "businessphone2",
        (false, HOME, 0) => "homephone",
        (false, HOME, 1) => "homephone2",
        (false, OTHER, 0) => "otherphone",
        (false, OTHER, 1) => "otherphone2",
        _ => return None,
    };
    typed(name)
}
