// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a refused `UpdateInboxRules` says of each operation, from answers a server may give.

use super::*;

/// An `UpdateInboxRules` answer refusing with `code`, `errors` its `RuleOperationErrors`' inside.
fn answer(code: &str, errors: &str) -> El {
    parse(&format!(
        "<s:Envelope><s:Body><m:UpdateInboxRulesResponse ResponseClass=\"Error\"><m:MessageText>Validation failed.</m:MessageText>\
         <m:ResponseCode>{code}</m:ResponseCode><m:DescriptiveLinkKey>0</m:DescriptiveLinkKey>\
         <m:RuleOperationErrors>{errors}</m:RuleOperationErrors></m:UpdateInboxRulesResponse></s:Body></s:Envelope>"
    ))
}

/// One refused operation at `index`, with `errors` (`<t:Error>…</t:Error>` each).
fn operation_error(index: &str, errors: &str) -> String {
    format!(
        "<t:RuleOperationError><t:OperationIndex>{index}</t:OperationIndex><t:ValidationErrors>{errors}</t:ValidationErrors></t:RuleOperationError>"
    )
}

fn one(field: &str, code: &str, words: &str) -> String {
    format!("<t:Error><t:FieldURI>{field}</t:FieldURI><t:ErrorCode>{code}</t:ErrorCode><t:ErrorMessage>{words}</t:ErrorMessage></t:Error>")
}

fn said(doc: &El, names: &[&str]) -> String {
    let names: Vec<String> = names.iter().map(|n| (*n).to_string()).collect();
    rule_update_checked(doc, &names).map(|()| "done".to_string()).unwrap_or_else(|e| e.to_string())
}

/// Each operation refused is named by its rule (its place when unknown), with each error's
/// field, code and words, the server's as they are.
#[test]
fn each_operation_refused_is_said_with_its_rule() {
    let errors = [
        operation_error("1", &one("RuleId", "DuplicatedOperationOnTheSameRule", "Only once.")),
        operation_error("0", &format!("{}{}", one("Actions", "MissingAction", "No action."), one("Conditions", "EmptyValueFound", ""))),
        operation_error("7", &one("DisplayName", "StringValueTooBig", "Too long.")),
    ]
    .concat();
    let e = said(&answer(VALIDATION, &errors), &["Newsletters", "Invoices"]);
    assert_eq!(
        e,
        "the server refused: Validation failed. (ErrorInboxRulesValidationError): \"Invoices\": RuleId DuplicatedOperationOnTheSameRule (Only once.); \
         \"Newsletters\": Actions MissingAction (No action.), Conditions EmptyValueFound; #8: DisplayName StringValueTooBig (Too long.)"
    );
}

/// A server's answer is hostile: so many operations and errors, values so long, a newline, a
/// token, an index that isn't one, a name not given: what's said stays bounded, on one line, the
/// token masked; never a panic.
#[test]
fn what_a_hostile_answer_says_is_bounded() {
    let long = "é".repeat(5000);
    let token = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJ4In0.c2lnbmF0dXJl";
    let many = (0..9).map(|i| one("F", &format!("C{i}"), "w")).collect::<String>();
    let mut errors = vec![
        operation_error("x", &one("RuleId", "Bad\ncode", &format!("{token} line\u{2028}two"))),
        operation_error("18446744073709551615", &one(&long, "C", "w")),
        operation_error("0", &many),
    ];
    errors.extend((0..20).map(|i| operation_error(&i.to_string(), "")));
    let e = said(&answer(VALIDATION, &errors.concat()), &["\u{7}"]);
    assert!(!e.contains('\n') && !e.contains('\u{2028}') && !e.contains('\u{7}'), "{e}");
    assert!(!e.contains(token) && e.contains("<redacted>"), "{e}");
    assert!(e.contains("?: RuleId Bad code"), "an index that isn't one: {e}");
    assert!(e.contains("#18446744073709551615: "), "{e}");
    assert!(e.contains("C4") && !e.contains("C5"), "five errors of one at most: {e}");
    assert!(e.ends_with("; +13"), "ten operations at most: {e}");
    assert!(e.chars().count() <= 300 + LONGEST_DETAIL, "{}", e.chars().count());
}

/// Any other refusal is said as before, with nothing more.
#[test]
fn another_refusal_is_said_as_before() {
    let doc = answer("ErrorRuleNotFound", &operation_error("0", &one("RuleId", "RuleNotFound", "Gone.")));
    assert_eq!(said(&doc, &["Newsletters"]), "the server refused: Validation failed.");
}
