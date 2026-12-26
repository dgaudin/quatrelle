// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake EWS server's directory: names resolved (`ResolveNames`) from the other mailboxes, the
//! Global Address List and, when the account's contacts are searched too, its contact groups,
//! each with its `MailboxType`; and a list's members (`ExpandDL`).

use super::*;

fn ok(inner: &str) -> String {
    format!("<m:R ResponseClass=\"Success\"><m:ResponseCode>NoError</m:ResponseCode>{inner}</m:R>")
}

impl Data {
    /// A mailbox's `MailboxType`, as set for its address (`Mailbox` otherwise).
    fn mailbox_type(&self, address: &str) -> &str {
        self.mailbox_types.iter().find(|(a, _)| a.eq_ignore_ascii_case(address)).map_or("Mailbox", |(_, t)| t.as_str())
    }

    /// A person or list as a `Mailbox` element.
    fn mailbox_xml(&self, name: &str, address: &str) -> String {
        format!(
            "<t:Mailbox><t:Name>{}</t:Name><t:EmailAddress>{}</t:EmailAddress><t:RoutingType>SMTP</t:RoutingType><t:MailboxType>{}</t:MailboxType></t:Mailbox>",
            esc(name),
            esc(address),
            esc(self.mailbox_type(address))
        )
    }

    /// `ResolveNames`: an exact address or Exchange address (another mailbox, or a person the
    /// directory knows), else the people whose name or address begins so and (searching the
    /// contacts too) the contact groups whose name begins so.
    pub(super) fn resolve_names(&mut self, op: &El) -> (String, Vec<String>) {
        let name = "ResolveNamesResponse".to_string();
        let scope = op.attr("SearchScope").unwrap_or("ActiveDirectory").to_string();
        if self.scopes.len() < 1000 {
            self.scopes.push(scope.clone());
            self.shapes.push(op.attr("ContactDataShape").unwrap_or_default().to_string());
        }
        let entry = op.child("UnresolvedEntry").map(|e| e.text.clone()).unwrap_or_default();
        // grommunio doesn't resolve an X.500 name.
        if entry.trim_start().starts_with('/') && self.grommunio.ignores_x500 {
            return (
                name,
                vec![
                    "<m:R ResponseClass=\"Error\"><m:MessageText>E-3259: no name resolution results</m:MessageText>\
                      <m:ResponseCode>ErrorNameResolutionNoResults</m:ResponseCode></m:R>"
                        .into(),
                ],
            );
        }
        // `SMTP:` asks for that exact address.
        let exact = entry.starts_with("SMTP:");
        let want = entry.strip_prefix("SMTP:").map_or(entry.clone(), str::to_string);
        // Another mailbox the server names by its Exchange address (its LegacyDN), or a person the
        // directory knows (X.500 name → address).
        let found = self
            .shared
            .iter()
            .find(|b| legacy_dn(&b.address).eq_ignore_ascii_case(&want) || b.address.eq_ignore_ascii_case(&want))
            .map(|b| (b.name.clone(), b.address.clone()))
            .or_else(|| self.directory.iter().find(|(dn, _)| dn.eq_ignore_ascii_case(&want)).map(|(_, email)| (email.clone(), email.clone())));
        // grommunio: only someone's whole address.
        let found = found.or_else(|| {
            self.people.iter().find(|(_, e)| self.grommunio.resolves_whole_addresses_only && e.eq_ignore_ascii_case(want.trim())).cloned()
        });
        let mut set: Vec<String> = Vec::new();
        if let Some((n, e)) = &found {
            set.push(self.mailbox_xml(n, e));
        } else if !self.grommunio.resolves_whole_addresses_only {
            // A name or an address begun (Exchange's ambiguous name resolution).
            let w = want.to_lowercase();
            let begun = |name: &str, email: &str| {
                !w.is_empty() && (email.to_lowercase().starts_with(&w) || name.to_lowercase().split(' ').any(|p| p.starts_with(&w)))
            };
            for (n, e) in self.people.iter().filter(|(n, e)| begun(n, e)) {
                set.push(self.mailbox_xml(n, e));
            }
            // The account's contact groups are in its Contacts folder, not in the directory.
            if scope != "ActiveDirectory" && !exact {
                for (n, id) in self.contact_groups.iter().filter(|(n, _)| !w.is_empty() && n.to_lowercase().starts_with(&w)) {
                    set.push(format!(
                        "<t:Mailbox><t:Name>{}</t:Name><t:ItemId Id=\"{}\" ChangeKey=\"EQ\"/><t:RoutingType>MAPIPDL</t:RoutingType>\
                         <t:MailboxType>PrivateDL</t:MailboxType></t:Mailbox>",
                        esc(n),
                        esc(id)
                    ));
                }
            }
        }
        let whole = op.attr("ReturnFullContactData") == Some("true");
        let contact = |m: &str| {
            let of = self.details.iter().find(|(a, _)| whole && m.contains(&format!("<t:EmailAddress>{}<", esc(a))));
            of.map(|(_, x)| format!("<t:Contact>{x}</t:Contact>")).unwrap_or_default()
        };
        let resolutions: String = set.iter().map(|m| format!("<t:Resolution>{m}{}</t:Resolution>", contact(m))).collect();
        let answer = match set.len() {
            0 => "<m:R ResponseClass=\"Error\"><m:MessageText>No results were found.</m:MessageText>\
                  <m:ResponseCode>ErrorNameResolutionNoResults</m:ResponseCode></m:R>"
                .to_string(),
            1 => ok(&format!("<m:ResolutionSet TotalItemsInView=\"1\" IncludesLastItemInRange=\"true\">{resolutions}</m:ResolutionSet>")),
            n => format!(
                "<m:R ResponseClass=\"Warning\"><m:ResponseCode>ErrorNameResolutionMultipleResults</m:ResponseCode>\
                 <m:ResolutionSet TotalItemsInView=\"{n}\" IncludesLastItemInRange=\"true\">{resolutions}</m:ResolutionSet></m:R>"
            ),
        };
        (name, vec![answer])
    }

    /// Whether an operation asks for a folder of a distribution list's (issue #320): a list has no
    /// mailbox, and Exchange says "No mailbox with such guid".
    pub(super) fn names_a_list(&self, op: &El) -> bool {
        if !matches!(op.name.as_str(), "GetFolder" | "FindItem" | "FindFolder" | "SyncFolderItems") {
            return false;
        }
        let mut found = Vec::new();
        op.all("Mailbox", &mut found);
        found.iter().filter_map(|m| m.text_of("EmailAddress")).any(|a| self.mailbox_type(a.trim()) == "PublicDL")
    }

    /// `ExpandDL`: the members of the list named by its address, or of the contact group named by
    /// its item id; a list nobody has, none.
    pub(super) fn expand_dl(&mut self, op: &El) -> (String, Vec<String>) {
        let mailbox = op.child("Mailbox");
        let id = mailbox.and_then(|m| m.child("ItemId")).and_then(|i| i.attr("Id")).map(str::to_string);
        if id.is_some() && self.grommunio.refuses_expand_by_id {
            return (
                "ExpandDLResponse".into(),
                vec![
                    "<m:R ResponseClass=\"Error\"><m:MessageText>E-3310: ExpandDL: no email address in request</m:MessageText>\
                      <m:ResponseCode>ErrorNameResolutionNoResults</m:ResponseCode></m:R>"
                        .into(),
                ],
            );
        }
        let address = mailbox.and_then(|m| m.text_of("EmailAddress")).unwrap_or("").trim().to_string();
        let members = self
            .list_members
            .iter()
            .find(|(k, _)| match &id {
                Some(id) => k == id,
                None => !address.is_empty() && k.eq_ignore_ascii_case(&address),
            })
            .map(|(_, m)| m.as_slice())
            .unwrap_or_default();
        let list: String = members.iter().map(|(n, e)| self.mailbox_xml(n, e)).collect();
        let n = members.len();
        (
            "ExpandDLResponse".into(),
            vec![ok(&format!("<m:DLExpansion TotalItemsInView=\"{n}\" IncludesLastItemInRange=\"true\">{list}</m:DLExpansion>"))],
        )
    }

    /// `GetItem` of one of the account's contact groups: Exchange's `DistributionList` with its
    /// `Members` when asked; grommunio's plain `Item` (name in `Subject`), with the members Outlook
    /// keeps in it only when it gives those ([`super::Grommunio::gives_member_props`]).
    pub(super) fn group_route(&mut self, op: &El) -> Option<(String, Vec<String>)> {
        if op.name != "GetItem" {
            return None;
        }
        let id = op.child("ItemIds").and_then(|i| i.kids.first()).and_then(|i| i.attr("Id"))?.to_string();
        let name = self.contact_groups.iter().find(|(_, i)| *i == id).map(|(n, _)| n.clone())?;
        let members: Vec<(String, String)> = self.list_members.iter().find(|(k, _)| *k == id).map(|(_, m)| m.clone()).unwrap_or_default();
        let wanted = |uri: &str| {
            let mut all = Vec::new();
            op.all("FieldURI", &mut all);
            all.iter().any(|f| f.attr("FieldURI") == Some(uri))
        };
        let head =
            format!("<t:ItemId Id=\"{}\" ChangeKey=\"EQ\"/><t:ItemClass>IPM.DistList</t:ItemClass><t:Subject>{}</t:Subject>", esc(&id), esc(&name));
        let item = if self.grommunio.refuses_expand_by_id {
            let props = if self.grommunio.gives_member_props && op.find("ExtendedFieldURI").is_some() {
                let values: String =
                    members.iter().map(|(n, e)| format!("<t:Value>{}</t:Value>", crate::imap::base64(&crate::pst::one_off_entry_id(n, e)))).collect();
                format!(
                    "<t:ExtendedProperty><t:ExtendedFieldURI DistinguishedPropertySetId=\"Address\" PropertyId=\"32852\" PropertyType=\"BinaryArray\"/>\
                     <t:Values>{values}</t:Values></t:ExtendedProperty>"
                )
            } else {
                String::new()
            };
            format!("<t:Item>{head}{props}</t:Item>")
        } else {
            let list: String = if wanted("distributionlist:Members") {
                let each: String = members
                    .iter()
                    .enumerate()
                    .map(|(n, (name, e))| format!("<t:Member Key=\"m{n}\">{}<t:Status>Normal</t:Status></t:Member>", self.mailbox_xml(name, e)))
                    .collect();
                format!("<t:Members>{each}</t:Members>")
            } else {
                String::new()
            };
            format!("<t:DistributionList>{head}{list}</t:DistributionList>")
        };
        Some(("GetItemResponse".into(), vec![ok(&format!("<m:Items>{item}</m:Items>"))]))
    }

    /// `FindPeople` in the directory (Exchange 2013 and later): the people whose name or address
    /// begins with the query, as personas.
    pub(super) fn find_people(&mut self, op: &El) -> (String, Vec<String>) {
        let w = op.text_of("QueryString").unwrap_or_default().trim().to_lowercase();
        let begun = |name: &str, email: &str| {
            !w.is_empty() && (email.to_lowercase().starts_with(&w) || name.to_lowercase().split(' ').any(|p| p.starts_with(&w)))
        };
        let people: Vec<String> = self
            .people
            .iter()
            .filter(|(n, e)| begun(n, e))
            .map(|(n, e)| {
                format!(
                    "<t:Persona><t:PersonaId Id=\"P-{}\"/><t:PersonaType>Person</t:PersonaType><t:DisplayName>{}</t:DisplayName>\
                     <t:EmailAddress><t:Name>{}</t:Name><t:EmailAddress>{}</t:EmailAddress><t:RoutingType>SMTP</t:RoutingType></t:EmailAddress></t:Persona>",
                    esc(e),
                    esc(n),
                    esc(n),
                    esc(e)
                )
            })
            .collect();
        let n = people.len();
        (
            "FindPeopleResponse".into(),
            vec![format!(
                "<m:ResponseCode>NoError</m:ResponseCode><m:People>{}</m:People><m:TotalNumberOfPeopleInView>{n}</m:TotalNumberOfPeopleInView>",
                people.concat()
            )],
        )
    }
}
