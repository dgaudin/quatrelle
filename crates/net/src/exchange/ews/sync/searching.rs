// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! EWS: the server searched — the words of a query as Exchange's own (`QueryString`), the folders
//! of a search box asked at once, and one folder's messages found to come into its list.

use quatrelle_model::search::Query as Search;

use super::*;
use crate::exchange::file_names::{Checked, NameCheck};

mod named;
mod words;
pub use named::files_named;
use words::{Terms, WORD_FIELDS, heard};

/// The query in Exchange's own syntax (`QueryString`, its Advanced Query Syntax): the words, and
/// the fields Quatrelle's queries name that Exchange knows too. A clause it has no word for
/// (`is:unread`, `keyword:…`) is left to the local index rather than sent as nonsense.
pub(crate) fn aqs_of(query: &str) -> String {
    use quatrelle_model::search::{Field, Query as ModelQuery, Term};
    let q = ModelQuery::parse(query);
    let mut out: Vec<String> = Vec::new();
    for c in q.clauses.iter().filter(|c| !c.negated) {
        let part = match &c.term {
            // Looked for in the files read on this computer.
            Term::Words(Field::Files, _) | Term::Phrase(Field::Files, _) => continue,
            Term::Words(field, ws) => {
                let prefix = match field {
                    Field::From => "from:",
                    Field::To => "to:",
                    Field::Subject => "subject:",
                    Field::Body => "body:",
                    Field::Attachment => "attachment:",
                    Field::Any | Field::Files => "",
                };
                ws.iter().map(|w| format!("{prefix}{w}")).collect::<Vec<_>>().join(" ")
            }
            Term::Phrase(field, s) => {
                let s = s.replace('"', " ");
                let prefix = match field {
                    Field::From => "from:",
                    Field::To => "to:",
                    Field::Subject => "subject:",
                    Field::Body => "body:",
                    Field::Attachment => "attachment:",
                    Field::Any | Field::Files => "",
                };
                format!("{prefix}\"{s}\"")
            }
            _ => continue,
        };
        out.push(part);
    }
    out.join(" ")
}

/// Messages the server finds for `query` in `folders` (paths), as the headers a sync reads:
/// Exchange searches with its own index, bodies included, so a message whose text isn't on this
/// computer is found too — what Outlook does. Each folder's answer is read (Exchange gives one a
/// folder); `limit` bounds the whole (its newest ones). A server that doesn't search by words
/// (it lists every message instead) is asked by the subject and the addresses, and what it gives
/// is checked against the words ([`Client::by_fields`]). A search by files' names is checked
/// against them, further pages read as finds go ([`named`]): the names told come too.
pub fn search(
    c: &Client,
    st: &mut State,
    store: &Store,
    account: &str,
    folders: &[String],
    query: &str,
    limit: usize,
) -> Result<(Vec<Summary>, Checked)> {
    let words = aqs_of(query);
    if words.is_empty() {
        return Ok(Default::default());
    }
    // The folders this account's state knows, and their ids on the server.
    let mut known: Vec<(String, String)> = Vec::new();
    for path in folders {
        if let Ok(id) = st.mailbox(path) {
            known.push((path.clone(), id.to_string()));
        }
        // A folder list of a mailbox's size (a hundred and ten here) is one small request; a
        // thousand would not be.
        if known.len() >= MAX_FOLDERS {
            break;
        }
    }
    if known.is_empty() {
        return Ok(Default::default());
    }
    #[cfg(test)]
    assert!(query != crate::fakes::fake_ews::PANICS, "a panic on purpose");
    let limit = limit.clamp(1, 500);
    let ids: Vec<&str> = known.iter().map(|(_, id)| id.as_str()).collect();
    let heeded = c.words_heeded(&ids)?;
    let terms = Terms::of(&words);
    // A page of the folders `of`, from `offset` on.
    let mut page = |st: &mut State, of: &[(String, String)], offset: usize| {
        let at = Page { offset, size: limit };
        if heeded == Some(false) {
            return c.by_fields(&terms, |condition| {
                found_in(c, st, account, of, &format!("<m:Restriction>{condition}</m:Restriction>"), "", at, Some(&terms))
            });
        }
        let answer = found_in(c, st, account, of, "", &format!("<m:QueryString>{}</m:QueryString>", esc(&words)), at, None)?;
        if heeded.is_none() && !answer.found.is_empty() {
            c.note_words_heeded(true);
        }
        Ok(answer)
    };
    let asked = Search::parse(query);
    if asked.asks_names().0 {
        return named::search(c, st, store, account, &known, &asked, limit, &mut page);
    }
    let mut found = page(st, &known, 0)?.into_result()?;
    found.truncate(limit);
    Ok((found, Checked::default()))
}

/// What of a folder's finds one request reads: from which one on, and how many.
#[derive(Clone, Copy, Debug)]
struct Page {
    offset: usize,
    size: usize,
}

/// The most folders one search asks at once.
const MAX_FOLDERS: usize = 250;
/// The most items read from one answer, whatever it holds.
const MAX_READ: usize = 20_000;
/// A word no message holds: a server that finds something for it didn't search by the words
/// (it listed the folders instead).
const NO_SUCH_WORD: &str = "qzx7vk0jwq3b";
/// The refusals of a condition the server doesn't take (a field it won't search).
const CONDITION_REFUSED: [&str; 4] =
    ["ErrorInvalidRestriction", "ErrorUnsupportedPathForQuery", "ErrorUnsupportedQueryFilter", "ErrorInvalidPropertyRequest"];

/// What a search's answer gave: what the folders that answered hold, those whose page was full
/// (by their place among the folders asked: more may follow), and — when none answered — the
/// first refusal (its code, and as an error).
struct Answer<T> {
    found: Vec<T>,
    full: Vec<usize>,
    refused: Option<(String, NetError)>,
}

impl<T> Answer<T> {
    fn nothing() -> Answer<T> {
        Answer { found: Vec::new(), full: Vec::new(), refused: None }
    }

    fn into_result(self) -> Result<Vec<T>> {
        match self.refused {
            Some((_, e)) => Err(e),
            None => Ok(self.found),
        }
    }
}

/// The response messages of an answer that aren't refusals, with their place (a search of
/// several folders is answered folder by folder, in the order asked), and the first refusal when
/// all are.
fn answered(doc: &El) -> Result<(Vec<(usize, &El)>, Option<(String, NetError)>)> {
    let all = messages(doc);
    if all.is_empty() {
        return Err(NetError::Protocol("an empty answer".into()));
    }
    let mut ok = Vec::new();
    let mut refused = None;
    for (n, m) in all.into_iter().enumerate() {
        match check_message(m) {
            Ok(()) => ok.push((n, m)),
            Err(e) => {
                let code = crate::ews::masked(m.text_of("ResponseCode").unwrap_or_default().trim());
                log::info!("ews: a search's folder was refused ({code})");
                refused.get_or_insert((code, e));
            }
        }
    }
    let refused = if ok.is_empty() { refused } else { None };
    Ok((ok, refused))
}

/// Whether a folder's page of finds may have more after it: as many as were asked for, and not
/// said to be the last.
fn page_full(m: &El, given: usize, size: usize) -> bool {
    given >= size && m.find("RootFolder").and_then(|r| r.attr("IncludesLastItemInRange")) != Some("true")
}

/// One `FindItem` over the folders `known` (path, id) with a condition (`restriction` or
/// `words`): a page of each one's messages with the headers a list shows, the newest first, those
/// `check` doesn't admit left out.
#[allow(clippy::too_many_arguments)]
fn found_in(
    c: &Client,
    st: &mut State,
    account: &str,
    known: &[(String, String)],
    restriction: &str,
    words: &str,
    page: Page,
    check: Option<&Terms>,
) -> Result<Answer<Summary>> {
    let Page { offset, size: limit } = page;
    let ids: String = known.iter().map(|(_, id)| format!("<t:FolderId Id=\"{}\"/>", esc(id))).collect();
    let doc = c.call(&format!(
        "<m:FindItem Traversal=\"Shallow\"><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>{HEADER_FIELDS}{FLAG_FIELDS}{WORD_FIELDS}\
         <t:FieldURI FieldURI=\"item:ParentFolderId\"/><t:FieldURI FieldURI=\"item:HasAttachments\"/><t:FieldURI FieldURI=\"item:Size\"/></t:AdditionalProperties></m:ItemShape>\
         <m:IndexedPageItemView MaxEntriesReturned=\"{limit}\" Offset=\"{offset}\" BasePoint=\"Beginning\"/>{restriction}\
         <m:SortOrder><t:FieldOrder Order=\"Descending\"><t:FieldURI FieldURI=\"item:DateTimeReceived\"/></t:FieldOrder></m:SortOrder>\
         <m:ParentFolderIds>{ids}</m:ParentFolderIds>{words}</m:FindItem>"
    ))?;
    let (ok, refused) = answered(&doc)?;
    let path_of: HashMap<&str, &str> = known.iter().map(|(path, id)| (id.as_str(), path.as_str())).collect();
    let mut out = Vec::new();
    let mut full = Vec::new();
    for (n, m) in ok {
        // The folder this answer is for, when an item doesn't say.
        let here = known.get(n).or(known.first()).map(|(path, _)| path.as_str()).unwrap_or_default();
        let items = m.find("Items").map(|i| i.kids.as_slice()).unwrap_or_default();
        if page_full(m, items.len(), limit) {
            full.push(n);
        }
        for it in items {
            if out.len() >= MAX_READ {
                break;
            }
            let Some(id) = it.child("ItemId").and_then(|i| i.attr("Id")) else { continue };
            if check.is_some_and(|t| !t.admits(&heard(it))) {
                continue;
            }
            // The folder it's in, by the id it says it belongs to (a request may span several).
            let folder = it.child("ParentFolderId").and_then(|p| p.attr("Id")).and_then(|i| path_of.get(i).copied()).unwrap_or(here);
            let key = MessageKey { account: account.to_string(), folder: folder.to_string(), validity: VALIDITY, uid: st.number(id)? };
            let received = it.text_of("DateTimeReceived").and_then(jmap::utc_date).unwrap_or(0);
            let size = it.text_of("Size").and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(0);
            let mut found = mime::summary_from_header(&header_block(it), key, flags(it), size, received);
            found.has_attachments = it.text_of("HasAttachments").is_some_and(|v| v == "true");
            out.push(found);
        }
    }
    // The newest of all the folders' finds.
    out.sort_by_key(|m| std::cmp::Reverse(m.received));
    Ok(Answer { found: out, full, refused })
}

/// The messages of `folder` the server finds for a search (issue #4), the newest `cap` of them:
/// its words as a `QueryString` (AQS), or, with none, its read and flag conditions as a
/// `Restriction`. Those not kept yet come into its list and stay there past the window while the
/// folder has them; one found by its files' names, once they say so ([`named`]). Their keys, how
/// many came in, and the names told.
pub fn find_on_server(
    c: &Client,
    st: &mut State,
    store: &Store,
    account: &str,
    folder: &str,
    query: &WordQuery,
    cap: usize,
) -> Result<(Vec<MessageKey>, usize, Checked)> {
    let id = st.mailbox(folder)?.to_string();
    if store.load_folder(account, folder)?.validity != VALIDITY {
        return Ok(Default::default());
    }
    let cap = cap.min(jmap::FOUND_MAX);
    let (ids, names) = match &query.names {
        Some(asked) => named::find(c, st, store, (account, folder), &id, query, asked, cap)?,
        None => (c.find(&id, query, Page { offset: 0, size: cap })?.into_result()?, Checked::default()),
    };
    let (keys, new) = bring_in(c, st, store, account, folder, &ids)?;
    Ok((keys, new, names))
}

/// Of the messages `ids`, those still in `folder`, brought into its list past the window as a
/// search does ([`find_on_server`]), [`jmap::FOUND_MAX`] at most: their keys.
pub(crate) fn bring_still_in(c: &Client, st: &mut State, store: &Store, account: &str, folder: &str, ids: &[String]) -> Result<Vec<MessageKey>> {
    let at = st.mailbox(folder)?.to_string();
    let ids: Vec<String> = c.still_in(&at, ids.get(..jmap::FOUND_MAX).unwrap_or(ids))?.into_iter().map(|(id, _)| id).collect();
    Ok(bring_in(c, st, store, account, folder, &ids)?.0)
}

/// The messages `ids` of `folder` in its list, those it hasn't yet asked for: their keys, and how
/// many came in.
fn bring_in(c: &Client, st: &mut State, store: &Store, account: &str, folder: &str, ids: &[String]) -> Result<(Vec<MessageKey>, usize)> {
    let mut fs = store.load_folder(account, folder)?;
    if fs.validity != VALIDITY {
        return Ok((Vec::new(), 0));
    }
    let numbers: Vec<u32> = ids.iter().map(|i| Ok(st.number(i)?)).collect::<Result<_>>()?;
    let missing: Vec<String> = ids.iter().zip(&numbers).filter(|(_, n)| fs.find(**n).is_none()).map(|(i, _)| i.clone()).collect();
    let mut new = 0;
    for it in c.headers(&missing)? {
        let Some(i) = it.child("ItemId").and_then(|i| i.attr("Id")) else { continue };
        let key = MessageKey { account: account.to_string(), folder: folder.to_string(), validity: VALIDITY, uid: st.number(i)? };
        if fs.find(key.uid).is_none() {
            fs.messages.push(item_summary(&it, key));
            new += 1;
        }
    }
    st.add_found(folder, &numbers);
    if new > 0 {
        sort_newest_first(&mut fs.messages);
        fs.uid_next = fs.messages.iter().map(|m| m.key.uid).max().unwrap_or(0).saturating_add(1);
        store.save_folder(account, folder, &fs)?;
    }
    Ok((numbers.iter().filter_map(|n| fs.find(*n).map(|m| m.key.clone())).collect(), new))
}

/// A search's read, flag and attachment conditions, each as a `Restriction` holds it.
fn conditions(q: &WordQuery) -> Vec<String> {
    let equal = |field: &str, value: &str| {
        format!("<t:IsEqualTo>{field}<t:FieldURIOrConstant><t:Constant Value=\"{value}\"/></t:FieldURIOrConstant></t:IsEqualTo>")
    };
    let mut parts = Vec::new();
    if let Some(u) = q.unread {
        parts.push(equal("<t:FieldURI FieldURI=\"message:IsRead\"/>", if u { "false" } else { "true" }));
    }
    if let Some(on) = q.flagged {
        let e = equal("<t:ExtendedFieldURI PropertyTag=\"0x1090\" PropertyType=\"Integer\"/>", "2");
        parts.push(if on { e } else { format!("<t:Not>{e}</t:Not>") });
    }
    if let Some(a) = q.attachment {
        parts.push(equal("<t:FieldURI FieldURI=\"item:HasAttachments\"/>", if a { "true" } else { "false" }));
    }
    parts
}

/// A `Restriction` of conditions, all needed (none: no restriction).
fn restriction_of(parts: &[String]) -> String {
    match parts.len() {
        0 => String::new(),
        1 => format!("<m:Restriction>{}</m:Restriction>", parts.concat()),
        _ => format!("<m:Restriction><t:And>{}</t:And></m:Restriction>", parts.concat()),
    }
}

impl Client {
    /// A page of the ids of a folder's messages a search finds, the newest first (at most a few
    /// hundred). Its words by Exchange's index, or — on a server that doesn't search by words —
    /// by the subject and the addresses ([`Client::by_fields`]).
    fn find(&self, folder: &str, q: &WordQuery, page: Page) -> Result<Answer<String>> {
        let page = Page { size: page.size.clamp(1, 1000), ..page };
        let base = conditions(q);
        if q.text.is_empty() {
            return self.found_ids(folder, &restriction_of(&base), "", q, page, None);
        }
        let heeded = self.words_heeded(&[folder])?;
        if heeded != Some(false) {
            let words = format!("<m:QueryString>{}</m:QueryString>", esc(&q.text));
            let answer = self.found_ids(folder, "", &words, q, page, None)?;
            if heeded.is_none() && !answer.found.is_empty() {
                self.note_words_heeded(true);
            }
            return Ok(answer);
        }
        let terms = Terms::of(&q.text);
        self.by_fields(&terms, |condition| {
            let all: Vec<String> = base.iter().cloned().chain([condition.to_string()]).collect();
            self.found_ids(folder, &restriction_of(&all), "", q, page, Some(&terms))
        })
    }

    /// One `FindItem` of a page of a folder's ids with a condition (`restriction` or `words`),
    /// those the query's marks or `check` don't admit left out.
    fn found_ids(&self, folder: &str, restriction: &str, words: &str, q: &WordQuery, page: Page, check: Option<&Terms>) -> Result<Answer<String>> {
        let Page { offset, size: limit } = page;
        let fields = if check.is_some() { WORD_FIELDS } else { "" };
        let doc = self.call(&format!(
            "<m:FindItem Traversal=\"Shallow\"><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>{FLAG_FIELDS}{fields}\
             <t:FieldURI FieldURI=\"item:HasAttachments\"/></t:AdditionalProperties></m:ItemShape>\
             <m:IndexedPageItemView MaxEntriesReturned=\"{limit}\" Offset=\"{offset}\" BasePoint=\"Beginning\"/>{restriction}\
             <m:SortOrder><t:FieldOrder Order=\"Descending\"><t:FieldURI FieldURI=\"item:DateTimeReceived\"/></t:FieldOrder></m:SortOrder>\
             <m:ParentFolderIds><t:FolderId Id=\"{}\"/></m:ParentFolderIds>{words}</m:FindItem>",
            esc(folder)
        ))?;
        let (ok, refused) = answered(&doc)?;
        let items = |m: &El| m.find("Items").map_or(0, |i| i.kids.len());
        let full = ok.iter().filter(|(_, m)| page_full(m, items(m), limit)).map(|(n, _)| *n).collect();
        let found = ok
            .iter()
            .flat_map(|(_, m)| m.find("Items").map(|i| i.kids.as_slice()).unwrap_or_default())
            .filter(|it| q.admits(&flags(it), it.text_of("HasAttachments").is_some_and(|v| v == "true")))
            .filter(|it| check.is_none_or(|t| t.admits(&heard(it))))
            .filter_map(|it| Some(it.child("ItemId")?.attr("Id")?.to_string()))
            .take(limit)
            .collect();
        Ok(Answer { found, full, refused })
    }

    /// Whether the server searches by words (`QueryString`), as far as this session knows: asked
    /// once of `folders` by a word no message holds. `Some(false)` when it finds something for it
    /// (it lists every message instead); `None` when it found nothing — the folders may be empty,
    /// so the first search that finds something tells.
    fn words_heeded(&self, folders: &[&str]) -> Result<Option<bool>> {
        if let Some(known) = self.words_searched() {
            return Ok(Some(known));
        }
        let ids: String = folders.iter().take(MAX_FOLDERS).map(|id| format!("<t:FolderId Id=\"{}\"/>", esc(id))).collect();
        let doc = self.call(&format!(
            "<m:FindItem Traversal=\"Shallow\"><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape></m:ItemShape>\
             <m:IndexedPageItemView MaxEntriesReturned=\"1\" Offset=\"0\" BasePoint=\"Beginning\"/>\
             <m:ParentFolderIds>{ids}</m:ParentFolderIds><m:QueryString>{NO_SUCH_WORD}</m:QueryString></m:FindItem>"
        ))?;
        let listed = messages(&doc)
            .into_iter()
            .filter(|m| m.attr("ResponseClass") != Some("Error"))
            .any(|m| m.find("Items").is_some_and(|i| !i.kids.is_empty()));
        if listed {
            self.note_words_heeded(false);
            return Ok(Some(false));
        }
        Ok(None)
    }

    /// A search asked again by the fields themselves ([`Terms::condition`]) on a server that
    /// doesn't search by words: `ask` makes the request for a condition. One the server won't
    /// take is asked again without the recipients (remembered for the session), and one refused
    /// so too finds nothing: the search of what this computer has is what's left. Words it can't
    /// ask (only for the body) find nothing on the server either.
    fn by_fields<T>(&self, terms: &Terms, mut ask: impl FnMut(&str) -> Result<Answer<T>>) -> Result<Answer<T>> {
        let mut narrow = self.learnt.narrow_search();
        loop {
            let Some(condition) = terms.condition(narrow) else {
                log::info!("ews: a search the server can't make by its fields (the words are for the body): left to this computer's");
                return Ok(Answer::nothing());
            };
            let answer = ask(&condition)?;
            match &answer.refused {
                Some((code, _)) if CONDITION_REFUSED.contains(&code.as_str()) && !narrow => {
                    log::info!("ews: the server won't search the recipients ({code}): asked by the subject and the sender this session");
                    self.learnt.note_narrow_search();
                    narrow = true;
                }
                Some((code, _)) if CONDITION_REFUSED.contains(&code.as_str()) => {
                    log::info!("ews: the server won't search by fields either ({code}): nothing found on the server");
                    return Ok(Answer::nothing());
                }
                _ => return Ok(answer),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ews::parse;

    /// A server that puts a token in a search's `ResponseCode` can't have it said in the log,
    /// nor in the refusal a caller logs as it is.
    #[test]
    fn a_refused_search_code_is_masked() {
        let token = "eyJhbGciOiJub25lIn0.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";
        let tap = crate::fakes::logs::tap(|l| l.contains("a search's folder was refused"));
        let doc = parse(&format!(
            "<Envelope><Body><m:FindItemResponse><m:ResponseMessages><m:FindItemResponseMessage ResponseClass=\"Error\">\
             <m:MessageText>no</m:MessageText><m:ResponseCode>{token}</m:ResponseCode></m:FindItemResponseMessage>\
             </m:ResponseMessages></m:FindItemResponse></Body></Envelope>"
        ));
        let (ok, refused) = answered(&doc).expect("an answer");
        assert!(ok.is_empty());
        let (code, e) = refused.expect("a refusal");
        assert!(!code.contains(token), "the code is masked: {code}");
        assert!(!e.to_string().contains(token), "the error is masked: {e}");
        assert!(!tap.lines().iter().any(|l| l.contains(token)), "the log is masked: {:?}", tap.lines());
        assert!(tap.lines().iter().any(|l| l.contains("<redacted>")), "the log says it masked: {:?}", tap.lines());
    }
}
