// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! `WWW-Authenticate` headers read whole: every challenge of every header, their parameters
//! in any order, quoted values with `\"` escapes — hostile input, so capped and never panicking.

/// One challenge: its scheme and its `name=value` parameters. A legacy `Scheme token68` (NTLM's
/// base64) is kept as a parameter with an empty name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Challenge {
    pub scheme: String,
    pub params: Vec<(String, String)>,
}

impl Challenge {
    /// The value of a parameter, whatever the case of its name.
    pub fn param(&self, name: &str) -> Option<&str> {
        self.params.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// At most this many challenges read.
const MAX_CHALLENGES: usize = 16;
/// At most this many parameters per challenge.
const MAX_PARAMS: usize = 32;
/// At most this many bytes per parameter value.
const MAX_VALUE: usize = 1024;
/// At most this many bytes per token68 (an NTLM challenge with many target-info pairs, a
/// Kerberos AP-REP): one longer is left out, never cut, as a cut one would be read as a wrong
/// challenge or a refused ticket.
const MAX_TOKEN68: usize = 16 * 1024;
/// At most this many bytes of headers read in all. A header that doesn't fit whole in what is
/// left isn't read: cut, its last token would be a wrong one.
const MAX_TOTAL: usize = 32 * 1024;

/// The challenges of `WWW-Authenticate` header values, in order. Never panics, never slices
/// off a char boundary (only ASCII delimiters are cut at), and stops at the caps.
pub fn challenges(headers: &[String]) -> Vec<Challenge> {
    let mut out = Vec::new();
    let mut read = 0usize;
    for h in headers {
        if read >= MAX_TOTAL || out.len() >= MAX_CHALLENGES {
            break;
        }
        let bytes = h.as_bytes();
        if bytes.len() > MAX_TOTAL - read {
            continue;
        }
        read += bytes.len();
        parse(bytes, &mut out);
    }
    out
}

/// Parse one header value into `out`, stopping at [`MAX_CHALLENGES`]. `b` is already cut at an
/// ASCII boundary (or is empty).
fn parse(b: &[u8], out: &mut Vec<Challenge>) {
    let mut i = 0usize;
    loop {
        // Skip spaces, tabs and commas between challenges.
        while i < b.len() && matches!(b[i], b' ' | b'\t' | b',') {
            i += 1;
        }
        if i >= b.len() || out.len() >= MAX_CHALLENGES {
            return;
        }
        // The scheme: a token, cut at a space, tab, '=', ',' or '"' (all ASCII, so the cut is at
        // a char boundary).
        let start = i;
        while i < b.len() && !matches!(b[i], b' ' | b'\t' | b'=' | b',' | b'"') {
            i += 1;
        }
        let scheme = String::from_utf8_lossy(&b[start..i]).into_owned();
        if scheme.is_empty() {
            return;
        }
        let mut params: Vec<(String, String)> = Vec::new();
        loop {
            let save = i;
            let mut comma = false;
            while i < b.len() && matches!(b[i], b' ' | b'\t' | b',') {
                comma |= b[i] == b',';
                i += 1;
            }
            if i >= b.len() {
                break;
            }
            let name_start = i;
            while i < b.len() && !matches!(b[i], b' ' | b'\t' | b'=' | b',' | b'"') {
                i += 1;
            }
            if i < b.len() && b[i] == b'=' && i > name_start {
                // Right after the scheme, '='s up to the end or a delimiter are a token68's
                // padding (base64 has one or two): the token, whole.
                let mut k = i;
                while k < b.len() && b[k] == b'=' {
                    k += 1;
                }
                if !comma && params.is_empty() && (k >= b.len() || matches!(b[k], b' ' | b'\t' | b',')) {
                    push_token68(&mut params, &b[name_start..k]);
                    i = k;
                    continue;
                }
                // `name=` followed by a value: a parameter. Followed by nothing (or another
                // delimiter): a token68's padding, in the position right after the scheme.
                let mut j = i + 1;
                while j < b.len() && matches!(b[j], b' ' | b'\t') {
                    j += 1;
                }
                if j < b.len() {
                    // Something follows the '=': a parameter's value.
                    let name = String::from_utf8_lossy(&b[name_start..i]).into_owned();
                    i += 1;
                    let value = read_value(b, &mut i);
                    if params.len() < MAX_PARAMS {
                        params.push((name, value));
                    }
                    continue;
                }
                if !comma && params.is_empty() {
                    // token68: the token goes on past '=' (base64 padding), to a space, tab,
                    // comma or quote.
                    let tstart = name_start;
                    while i < b.len() && !matches!(b[i], b' ' | b'\t' | b',' | b'"') {
                        i += 1;
                    }
                    if i > tstart {
                        push_token68(&mut params, &b[tstart..i]);
                    }
                    continue;
                }
                // A parameter with an empty value, after a comma: taken as it is.
                let name = String::from_utf8_lossy(&b[name_start..i]).into_owned();
                i += 1;
                let value = read_value(b, &mut i);
                if params.len() < MAX_PARAMS {
                    params.push((name, value));
                }
                continue;
            }
            if !comma && params.is_empty() && i > name_start {
                // A bare token right after the scheme: the challenge's token68.
                push_token68(&mut params, &b[name_start..i]);
                continue;
            }
            // Otherwise what follows is the next challenge's scheme.
            i = save;
            break;
        }
        out.push(Challenge { scheme, params });
    }
}

/// A challenge's token68, kept whole under [`MAX_TOKEN68`] bytes, left out past it.
fn push_token68(params: &mut Vec<(String, String)>, raw: &[u8]) {
    if raw.len() <= MAX_TOKEN68 && params.len() < MAX_PARAMS {
        params.push((String::new(), String::from_utf8_lossy(raw).into_owned()));
    }
}

/// The value after `name=`, `i` left past it: a quoted string (with `\"` and `\\` escapes) or a
/// bare token cut at a space, tab or comma.
fn read_value(b: &[u8], i: &mut usize) -> String {
    while *i < b.len() && matches!(b[*i], b' ' | b'\t') {
        *i += 1;
    }
    let mut value = String::new();
    if *i < b.len() && b[*i] == b'"' {
        *i += 1;
        while *i < b.len() && value.len() < MAX_VALUE {
            match b[*i] {
                b'"' => {
                    *i += 1;
                    break;
                }
                b'\\' if *i + 1 < b.len() => {
                    // The escaped byte as a char: ASCII escapes are the norm; a multibyte
                    // escape is kept as its bytes.
                    let len = utf8_len(b[*i + 1]);
                    if let Some(seq) = b.get(*i + 1..*i + 1 + len) {
                        value.push_str(&String::from_utf8_lossy(seq));
                        *i += 1 + len;
                    } else {
                        *i += 1;
                    }
                }
                c => {
                    let len = utf8_len(c);
                    if let Some(seq) = b.get(*i..*i + len) {
                        value.push_str(&String::from_utf8_lossy(seq));
                        *i += len;
                    } else {
                        *i += 1;
                    }
                }
            }
        }
    } else {
        let start = *i;
        while *i < b.len() && !matches!(b[*i], b' ' | b'\t' | b',') {
            *i += 1;
        }
        value = String::from_utf8_lossy(&b[start..*i]).into_owned();
    }
    cap(value)
}

/// At most [`MAX_VALUE`] bytes, cut at a char boundary.
fn cap(s: String) -> String {
    if s.len() <= MAX_VALUE {
        s
    } else {
        match s.char_indices().find(|(i, _)| *i >= MAX_VALUE) {
            Some((i, _)) => s[..i].to_string(),
            None => s,
        }
    }
}

/// The length of the UTF-8 sequence starting with byte `b` (1 if it isn't a start byte).
fn utf8_len(b: u8) -> usize {
    if b < 0x80 {
        1
    } else if b >= 0xF0 {
        4
    } else if b >= 0xE0 {
        3
    } else if b >= 0xC0 {
        2
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenges_read_several_headers_and_unknown_params() {
        let headers = vec![
            "Bearer client_id=\"x\", authorization_uri=\"https://mail.example.org/adfs/oauth2/authorize\", issuer_kind=\"ADFS\", error=\"invalid_token\"".to_string(),
            "Basic realm=\"r\"".to_string(),
            "Negotiate".to_string(),
        ];
        let cs = challenges(&headers);
        assert_eq!(cs.len(), 3, "{cs:?}");
        assert_eq!(cs[0].scheme, "Bearer");
        assert_eq!(cs[0].param("error"), Some("invalid_token"));
        assert_eq!(cs[0].param("ERROR"), Some("invalid_token"), "the name's case aside");
        assert_eq!(cs[0].param("client_id"), Some("x"));
        assert_eq!(cs[0].param("authorization_uri"), Some("https://mail.example.org/adfs/oauth2/authorize"));
        assert_eq!(cs[0].param("issuer_kind"), Some("ADFS"), "an unknown parameter is kept, in its order");
        assert_eq!(cs[1].scheme, "Basic");
        assert_eq!(cs[1].param("realm"), Some("r"));
        assert_eq!(cs[2].scheme, "Negotiate");
        assert!(cs[2].params.is_empty());
        // A quoted value with escapes, and token68s (NTLM's).
        let cs = challenges(&["Bearer error=\"invalid_\\\"token\\\"\"".to_string(), "NTLM dG9rZW4=".to_string(), "Negotiate, NTLM abc".to_string()]);
        assert_eq!(cs[0].param("error"), Some("invalid_\"token\""), "{:?}", cs[0]);
        assert_eq!(cs[1].scheme, "NTLM");
        assert_eq!(cs[1].param(""), Some("dG9rZW4="), "the token68 is kept under an empty name");
        assert_eq!(cs[2].scheme, "Negotiate");
        assert_eq!(cs[3].scheme, "NTLM");
        assert_eq!(cs[3].param(""), Some("abc"));
        // Junk never panics and reads what it can.
        for junk in ["", ",", "=", "\"", "Bearer =", "Bearer \"", "Bearer a=\"", "🦀, Basic realm=\"r\"", &format!("Bearer x={}", "v".repeat(5000))]
        {
            let _ = challenges(&[junk.to_string()]);
        }
        let cs = challenges(&["🦀, Basic realm=\"r\"".to_string()]);
        assert_eq!(cs.len(), 2, "{cs:?}");
        assert_eq!(cs[1].scheme, "Basic");
        assert_eq!(cs[1].param("realm"), Some("r"));
    }

    /// A token68 ending in two '=' (an NTLM challenge whose length leaves two bytes over) is the
    /// token, whole: not a parameter named after its start with "=" as its value, which left an
    /// on-premises Exchange's NTLM sign-in without its challenge.
    #[test]
    fn a_token68_padded_with_two_equals_is_kept_whole() {
        for token in ["dG9rZW5zMQ==", "TlRMTVNTUAACAAAADAAMADgAAAAFgomi==", "YQ==", "dG9rZW4=", "dG9rZW5z"] {
            for scheme in ["NTLM", "Negotiate"] {
                let cs = challenges(&[format!("{scheme} {token}")]);
                assert_eq!(cs.len(), 1, "{cs:?}");
                assert_eq!(cs[0].param(""), Some(token), "{scheme} {token}: {cs:?}");
                assert_eq!(cs[0].params.len(), 1, "{cs:?}");
            }
        }
        // Followed by another challenge, in the same header.
        let cs = challenges(&["NTLM dG9rZW5zMQ==, Basic realm=\"r\"".to_string()]);
        assert_eq!(cs.len(), 2, "{cs:?}");
        assert_eq!(cs[0].param(""), Some("dG9rZW5zMQ=="));
        assert_eq!(cs[1].param("realm"), Some("r"));
        // A parameter after the scheme is still one.
        let cs = challenges(&["Bearer error=\"x\"".to_string(), "Basic realm==r".to_string()]);
        assert_eq!(cs[0].param("error"), Some("x"));
        assert_eq!(cs[1].param("realm"), Some("=r"), "{cs:?}");
    }

    #[test]
    fn challenges_are_capped() {
        // 100 challenges: 16 read.
        let many: Vec<String> = (0..100).map(|i| format!("Scheme{i}")).collect();
        assert_eq!(challenges(&many).len(), 16);
        // 100 parameters on one challenge: 32 read.
        let params = (0..100).map(|i| format!("p{i}=\"v\"")).collect::<Vec<_>>().join(", ");
        let cs = challenges(&[format!("Bearer {params}")]);
        assert_eq!(cs.len(), 1);
        assert_eq!(cs[0].params.len(), 32);
        // One value over 1024 bytes: cut at 1024 bytes, on a char boundary.
        let cs = challenges(&[format!("Bearer error=\"{}\"", "v".repeat(5000))]);
        assert_eq!(cs[0].param("error").map(str::len), Some(1024));
        let cs = challenges(&[format!("Bearer error=\"{}\"", "é".repeat(5000))]);
        assert_eq!(cs[0].param("error").map(str::len), Some(1024), "cut at a char boundary, not inside é");
        // Many headers: the reading stops at the challenges' cap, within the bytes' cap.
        let wide: Vec<String> = (0..40).map(|_| "x".repeat(512)).collect();
        let cs = challenges(&wide);
        assert!(cs.len() <= 16);
        let read: usize = cs.iter().map(|c| c.scheme.len()).sum();
        assert!(read <= 8 * 1024, "{read}");
    }

    /// A token68 longer than a parameter's cap (an NTLM challenge with many target-info pairs,
    /// a Kerberos AP-REP) comes back whole, never cut into a wrong one; one past its own cap is
    /// left out rather than cut.
    #[test]
    fn a_long_token68_is_read_whole() {
        let token = "QUJD".repeat(500);
        let cs = challenges(&[format!("NTLM {token}")]);
        assert_eq!(cs[0].param(""), Some(token.as_str()), "a 2000-character token");
        let padded = format!("{token}==");
        let cs = challenges(&[format!("Negotiate {padded}")]);
        assert_eq!(cs[0].param(""), Some(padded.as_str()), "with its padding");
        let huge = "QUJD".repeat(5000);
        let cs = challenges(&[format!("NTLM {huge}")]);
        assert_eq!(cs.len(), 1);
        assert_eq!(cs[0].param(""), None, "never a cut token");
    }

    #[cfg(test)]
    mod round {
        use super::*;
        use proptest::prelude::*;

        /// A raw parameter value; the serializer escapes `"` and `\` for the quoted string.
        fn value() -> impl Strategy<Value = String> {
            prop::collection::vec(any::<char>(), 0..20).prop_map(|cs| cs.into_iter().collect::<String>())
        }

        fn esc(s: &str) -> String {
            s.chars()
                .map(|c| match c {
                    '"' => "\\\"".to_string(),
                    '\\' => "\\\\".to_string(),
                    c => c.to_string(),
                })
                .collect()
        }

        proptest! {
            /// What is written as a header comes back as the same challenges.
            #[test]
            fn challenges_round_trip(
                schemes in prop::collection::vec(prop::sample::select(vec!["Bearer", "Basic", "Negotiate", "NTLM", "Scheme"]), 1..6),
                params in prop::collection::vec((prop::sample::select(vec!["error", "realm", "client_id", "authorization_uri", "x"]), value()), 0..6),
            ) {
                let mut header = String::new();
                for (n, scheme) in schemes.iter().enumerate() {
                    if n > 0 {
                        header.push_str(", ");
                    }
                    header.push_str(scheme);
                    if n == 0 {
                        for (k, v) in &params {
                            header.push_str(&format!(", {k}=\"{}\"", esc(v)));
                        }
                    }
                }
                let cs = challenges(&[header.clone()]);
                prop_assert_eq!(cs.len(), schemes.len(), "{:?}", header);
                for (c, scheme) in cs.iter().zip(schemes.iter()) {
                    prop_assert_eq!(&c.scheme, scheme, "{:?}", header);
                }
                if let Some((_, v)) = params.iter().find(|(k, _)| *k == "error") {
                    prop_assert_eq!(cs[0].param("error"), Some(v.as_str()), "{:?}", header);
                }
            }
        }
    }
}
