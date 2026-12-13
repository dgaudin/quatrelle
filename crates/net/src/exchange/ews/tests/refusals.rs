// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! EWS: a refusal says which fields Exchange named in its `MessageXml`, as far as they look
//! like names. Two meetings refused at every sync on 04/11 ("Set action is invalid
//! for property.") said nothing of the field, which was dropped; named, it was found:
//! `calendar:StartTimeZone`.

use super::*;

const TEXT: &str = "Set action is invalid for property.";

/// What `check_message` makes of a refusal with this code (written as XML text) carrying this
/// `MessageXml` (none when empty).
fn refused(code: &str, xml: &str) -> NetError {
    let more = if xml.is_empty() { String::new() } else { format!("<m:MessageXml>{xml}</m:MessageXml>") };
    let doc = parse(&format!(
        "<s:Envelope xmlns:s=\"x\"><s:Body><m:CreateItemResponse><m:ResponseMessages>\
         <m:CreateItemResponseMessage ResponseClass=\"Error\"><m:MessageText>{TEXT}</m:MessageText>\
         <m:ResponseCode>{code}</m:ResponseCode>{more}<m:DescriptiveLinkKey>0</m:DescriptiveLinkKey><m:Items/>\
         </m:CreateItemResponseMessage></m:ResponseMessages></m:CreateItemResponse></s:Body></s:Envelope>"
    ));
    match messages(&doc).first().map(|m| check_message(m)) {
        Some(Err(e)) => e,
        other => panic!("{other:?}"),
    }
}

/// What `check_message` says of an `ErrorInvalidPropertySet` refusal carrying this
/// `MessageXml` (none when empty).
fn said(xml: &str) -> String {
    match refused("ErrorInvalidPropertySet", xml) {
        NetError::No(text) => text,
        other => panic!("{other:?}"),
    }
}

fn naming(names: &str) -> String {
    format!("{TEXT} (ErrorInvalidPropertySet: {names})")
}

#[test]
fn a_refusal_names_the_fields() {
    assert_eq!(said("<t:FieldURI FieldURI=\"calendar:Organizer\"/>"), naming("calendar:Organizer"));
    // Extended fields by their tag or name, and indexed ones, the same way, in Exchange's order.
    let kinds = "<t:ExtendedFieldURI PropertyTag=\"0x1090\" PropertyType=\"Integer\"/>\
                 <t:IndexedFieldURI FieldURI=\"contacts:EmailAddress\" FieldIndex=\"EmailAddress1\"/>\
                 <t:ExtendedFieldURI DistinguishedPropertySetId=\"PublicStrings\" PropertyName=\"Keywords\" PropertyType=\"String\"/>";
    assert_eq!(said(kinds), naming("0x1090, contacts:EmailAddress, Keywords"));
    // Ten fields: the first three.
    let ten: String = (0..10).map(|i| format!("<t:FieldURI FieldURI=\"item:F{i}\"/>")).collect();
    assert_eq!(said(&ten), naming("item:F0, item:F1, item:F2"));
    // The server's words: only what looks like a name is said (80 bytes at most, nothing but
    // ASCII letters, digits and `:_-.`).
    let long = format!("calendar:{}", "a".repeat(72));
    let longest = format!("calendar:{}", "b".repeat(71));
    let odd = format!(
        "<t:FieldURI FieldURI=\"{long}\"/><t:FieldURI FieldURI=\"a b\"/><t:FieldURI FieldURI=\"x&lt;y\"/>\
         <t:FieldURI FieldURI=\"caf\u{e9}:x\"/><t:FieldURI FieldURI=\"\"/><t:FieldURI/><t:FieldURI FieldURI=\"item:Subject\"/>"
    );
    assert_eq!(said(&odd), naming("item:Subject"));
    assert_eq!(said(&format!("<t:FieldURI FieldURI=\"{longest}\"/>")), naming(&longest), "80 bytes is a name still");
    // None named: the text as it always was.
    assert_eq!(said(""), TEXT);
    assert_eq!(said("<t:Value Name=\"BackOffMilliseconds\">10</t:Value>"), TEXT);
    assert_eq!(said(&format!("<t:FieldURI FieldURI=\"{long}\"/>")), TEXT, "nothing fit to name");
    // Hostile: deep, and many.
    let deep = format!("{}<t:FieldURI FieldURI=\"item:Deep\"/>{}", "<t:Path>".repeat(5_000), "</t:Path>".repeat(5_000));
    assert!(said(&deep).starts_with(TEXT));
    let many = "<t:FieldURI FieldURI=\"bad name\"/>".repeat(20_000);
    assert_eq!(said(&many), TEXT);
}

/// A server that reflects the `Bearer` it was sent in a field's name (a `MessageXml` attribute)
/// or in the code can't have it said, nor reach a caller that logs the error as it is.
#[test]
fn a_token_reflected_in_a_field_name_or_a_code_is_not_said() {
    let token = "eyJhbGciOiJub25lIn0.eyJzdWIiOiIxMjM0NTY3ODkwIn0";
    assert_eq!(said(&format!("<t:FieldURI FieldURI=\"{token}\"/>")), TEXT, "a token-shaped name isn't a field");
    let field = "<t:FieldURI FieldURI=\"calendar:Organizer\"/>";
    let text = refused(token, field).to_string();
    assert!(!text.contains(token), "a token-shaped code isn't said: {text}");
    assert!(text.contains("calendar:Organizer"), "the real field is still said: {text}");
}

/// Calendar properties are often named by their id in a property set: said as `{set}:{id}`, or
/// the id alone without a set, under the same rules.
#[test]
fn an_extended_field_is_named_by_its_id_in_its_set() {
    let distinguished = "<t:ExtendedFieldURI DistinguishedPropertySetId=\"Appointment\" PropertyId=\"33315\" PropertyType=\"Integer\"/>";
    assert_eq!(said(distinguished), naming("Appointment:33315"));
    let guid = "<t:ExtendedFieldURI PropertySetId=\"00062002-0000-0000-C000-000000000046\" PropertyId=\"33315\" PropertyType=\"Integer\"/>";
    assert_eq!(said(guid), naming("00062002-0000-0000-C000-000000000046:33315"));
    assert_eq!(said("<t:ExtendedFieldURI PropertyId=\"33315\" PropertyType=\"Integer\"/>"), naming("33315"));
    // A set or an id that isn't a name, or the two too long together: not said.
    let odd = format!(
        "<t:ExtendedFieldURI PropertySetId=\"a b\" PropertyId=\"1\"/><t:ExtendedFieldURI DistinguishedPropertySetId=\"Common\" PropertyId=\"x&lt;\"/>\
         <t:ExtendedFieldURI PropertySetId=\"{}\" PropertyId=\"{}\"/><t:ExtendedFieldURI PropertyType=\"String\"/>",
        "s".repeat(40),
        "9".repeat(40)
    );
    assert_eq!(said(&odd), TEXT);
}

/// The code goes in as a name does: one that doesn't look like a code is left out, the fields
/// still said.
#[test]
fn a_code_is_said_only_when_it_looks_like_one() {
    let field = "<t:FieldURI FieldURI=\"calendar:Organizer\"/>";
    for code in ["Error &lt;Bad&gt; code", &"E".repeat(81), "Errør"] {
        assert!(matches!(refused(code, field), NetError::No(t) if t == format!("{TEXT} (calendar:Organizer)")), "{code}");
    }
    assert!(matches!(refused("", field), NetError::No(t) if t == format!("{TEXT} (calendar:Organizer)")));
}
