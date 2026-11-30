//! Paying several recipients in one transaction (ZIP 321), as Lock it Mac
//! builds 17-18 (Contacts.swift: PaymentRequest.parseAll, BatchRequest,
//! BatchRow; WalletEngine.checkBatch). All of them, or none.
//!
//! A request is read here field by field, so every field of every payment is
//! checked before anything is shown: one bad field refuses the whole
//! request. Lock it then rebuilds the request from the checked rows, so what
//! the receipt shows is exactly what the engine is asked to pay.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::amount::parse_zec;

/// At most this many recipients in one payment (one transaction).
pub const MAX_PAYMENTS: usize = 50;

/// A note in a request that is not text is shown as this, never raw.
pub const NOT_TEXT: &str = "(a note that is not text)";

/// One payment read from a request.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestPayment {
    /// The address, as written in the request.
    pub address: String,
    /// The amount as written ("0.25"), if any.
    pub amount: Option<String>,
    /// The note as text, or [`NOT_TEXT`].
    pub memo: Option<String>,
    /// The note's bytes exactly as requested (ZIP 321: sent unchanged).
    pub memo_bytes: Option<Vec<u8>>,
    /// A label or message, shown but never paid.
    pub label: Option<String>,
}

/// Why a request was refused. Payment numbers start at 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RequestProblem {
    /// It does not start with "zcash:".
    NotARequest,
    /// No address at all.
    NoAddress,
    /// An amount that is not a number above zero with at most 8 decimals.
    BadAmount,
    /// A note that is not base64url, or longer than 512 bytes.
    BadMemo,
    /// A required ("req-") field Lock it does not know.
    Unsupported,
    /// The same field twice.
    Repeated,
    /// An index that is not 1 to 9999 without leading zeros.
    BadIndex,
    /// More than [`MAX_PAYMENTS`] payments.
    TooMany(usize),
    /// Payment n has no amount (in a request for several).
    MissingAmount(usize),
    /// Payment n has no address.
    NoAddressIn(usize),
}

impl std::fmt::Display for RequestProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotARequest => write!(f, "That is not a Zcash payment request."),
            Self::NoAddress => write!(f, "This payment request has no address."),
            Self::BadAmount => write!(f, "The amount in this payment request is not valid."),
            Self::BadMemo => write!(f, "The note in this payment request could not be read."),
            Self::Unsupported => write!(f, "This payment request asks for something Lock it does not support, so nothing was filled in. Ask the sender for a plain request."),
            Self::Repeated => write!(f, "This payment request names the same field twice, so it cannot be read safely. Nothing was filled in."),
            Self::BadIndex => write!(f, "This payment request numbers its payments in a way Lock it cannot read safely. Nothing was filled in."),
            Self::TooMany(n) => write!(f, "This request pays {n} recipients; Lock it pays at most {MAX_PAYMENTS} in one go. Nothing was filled in."),
            Self::MissingAmount(n) => write!(f, "Payment {n} in this request has no amount. In a request for several recipients every payment needs one. Nothing was filled in."),
            Self::NoAddressIn(n) => write!(f, "Payment {n} in this request has no address. Nothing was filled in."),
        }
    }
}

/// Whether `text` is a "zcash:" request.
pub fn is_request(text: &str) -> bool {
    text.trim().to_lowercase().starts_with("zcash:")
}

/// Every payment in a request, in the order of their numbers (the one
/// without a number first). Every field of every payment is checked before
/// anything is returned: one bad field refuses the whole request.
pub fn parse_all(text: &str) -> Result<Vec<RequestPayment>, RequestProblem> {
    let t = text.trim();
    if !is_request(t) {
        return Err(RequestProblem::NotARequest);
    }
    let rest = &t["zcash:".len()..];
    let (path, query) = match rest.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (rest, None),
    };
    // Index 0 is the payment without a number ("address", "amount").
    let mut payments: BTreeMap<u32, RequestPayment> = BTreeMap::new();
    if !path.is_empty() {
        payments.insert(0, RequestPayment { address: path.to_owned(), ..Default::default() });
    }
    if let Some(query) = query {
        let mut seen = HashSet::new();
        for pair in query.split('&').filter(|p| !p.is_empty()) {
            let (raw_key, value) = pair.split_once('=').unwrap_or((pair, ""));
            let raw_key = raw_key.to_lowercase();
            // ZIP 321: a required ("req-") parameter Lock it does not know
            // means the request must not be paid; a field twice is refused
            // rather than guessed (iPhone audit C-20).
            if raw_key.starts_with("req-") {
                return Err(RequestProblem::Unsupported);
            }
            if !seen.insert(raw_key.clone()) {
                return Err(RequestProblem::Repeated);
            }
            let (name, index) = split_key(&raw_key)?;
            let p = payments.entry(index).or_default();
            match name {
                "address" => {
                    // The address in "zcash:<address>?" counts as "address".
                    if !p.address.is_empty() {
                        return Err(RequestProblem::Repeated);
                    }
                    p.address = value.to_owned();
                }
                "amount" => {
                    if !plain_amount(value) {
                        return Err(RequestProblem::BadAmount);
                    }
                    p.amount = Some(value.to_owned());
                }
                "memo" => {
                    let bytes = memo_bytes(value).ok_or(RequestProblem::BadMemo)?;
                    p.memo = Some(memo_text(&bytes));
                    p.memo_bytes = Some(bytes);
                }
                "label" => p.label = Some(percent_decoded(value)),
                "message" => {
                    if p.label.is_none() {
                        p.label = Some(percent_decoded(value));
                    }
                }
                _ => {} // Other parameters may be ignored (ZIP 321).
            }
        }
    }
    let mut ordered: Vec<RequestPayment> = payments.into_values().collect();
    for p in &mut ordered {
        if p.memo.as_deref() == Some("") {
            p.memo = None;
        }
    }
    match ordered.len() {
        0 => Err(RequestProblem::NoAddress),
        1 if ordered[0].address.is_empty() => Err(RequestProblem::NoAddress),
        1 => Ok(ordered),
        n if n > MAX_PAYMENTS => Err(RequestProblem::TooMany(n)),
        _ => {
            for (i, p) in ordered.iter().enumerate() {
                if p.address.is_empty() {
                    return Err(RequestProblem::NoAddressIn(i + 1));
                }
                if p.amount.is_none() {
                    return Err(RequestProblem::MissingAmount(i + 1));
                }
            }
            Ok(ordered)
        }
    }
}

/// A request for several recipients, or `None` for one (the normal Send form).
pub fn batch_from(text: &str) -> Result<Option<Vec<RequestPayment>>, RequestProblem> {
    let all = parse_all(text)?;
    Ok((all.len() > 1).then_some(all))
}

/// "amount.12" -> ("amount", 12); "amount" -> ("amount", 0). ZIP 321: an
/// index is 1 to 9999 without leading zeros.
fn split_key(key: &str) -> Result<(&str, u32), RequestProblem> {
    let Some((name, digits)) = key.split_once('.') else { return Ok((key, 0)) };
    let ok = !digits.is_empty()
        && digits.len() <= 4
        && digits.chars().all(|c| c.is_ascii_digit())
        && !digits.starts_with('0');
    if !ok {
        return Err(RequestProblem::BadIndex);
    }
    Ok((name, digits.parse().map_err(|_| RequestProblem::BadIndex)?))
}

/// "123" or "0.25": digits, at most 8 decimals, above zero, at most 21 million.
fn plain_amount(value: &str) -> bool {
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    if whole.is_empty() || !whole.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    if value.contains('.') && (fraction.is_empty() || fraction.len() > 8 || !fraction.chars().all(|c| c.is_ascii_digit())) {
        return false;
    }
    matches!(zats_of(value), Some(z) if z > 0 && z <= 21_000_000 * 100_000_000)
}

/// A plain amount ("0.25") in zatoshi.
pub fn zats_of(value: &str) -> Option<u64> {
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    if whole.len() > 10 || fraction.len() > 8 {
        return None;
    }
    let w: u64 = if whole.is_empty() { 0 } else { whole.parse().ok()? };
    let f: u64 = format!("{fraction:0<8}").parse().ok()?;
    w.checked_mul(100_000_000)?.checked_add(f)
}

/// 10,000 zatoshi -> "0.0001": ZEC as a ZIP-321 request writes it.
pub fn zip321_amount(zats: u64) -> String {
    let whole = zats / 100_000_000;
    let mut fraction = format!("{:08}", zats % 100_000_000);
    while fraction.ends_with('0') {
        fraction.pop();
    }
    if fraction.is_empty() { whole.to_string() } else { format!("{whole}.{fraction}") }
}

/// base64url, with or without padding; at most 512 bytes.
pub fn memo_bytes(value: &str) -> Option<Vec<u8>> {
    let mut bits: u32 = 0;
    let mut count = 0;
    let mut out = Vec::new();
    let trimmed = value.trim_end_matches('=');
    for c in trimmed.chars() {
        let v = match c {
            'A'..='Z' => c as u32 - 'A' as u32,
            'a'..='z' => c as u32 - 'a' as u32 + 26,
            '0'..='9' => c as u32 - '0' as u32 + 52,
            '-' | '+' => 62,
            '_' | '/' => 63,
            _ => return None,
        };
        bits = (bits << 6) | v;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
            bits &= (1 << count) - 1;
        }
    }
    // A lone leftover character (6 bits) is not base64.
    if trimmed.len() % 4 == 1 {
        return None;
    }
    (out.len() <= 512).then_some(out)
}

/// base64url without padding, as ZIP 321 writes a memo.
pub fn memo_value(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        let chars = chunk.len() + 1;
        for i in 0..chars {
            out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

/// The note as text; bytes that are not text are said so, never shown raw.
pub fn memo_text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.trim_matches('\0').to_owned(),
        Err(_) => NOT_TEXT.to_owned(),
    }
}

fn percent_decoded(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Some(v) = std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| value.to_owned())
}

/// The request as Lock it sends it to the engine: the first payment without
/// a number, then .2, .3, ...; labels are left out (shown, not paid).
pub fn rebuilt_uri(payments: &[RequestPayment]) -> String {
    let mut fields = Vec::new();
    for (n, p) in payments.iter().enumerate() {
        let suffix = if n == 0 { String::new() } else { format!(".{}", n + 1) };
        fields.push(format!("address{suffix}={}", p.address));
        if let Some(amount) = &p.amount {
            fields.push(format!("amount{suffix}={amount}"));
        }
        if let Some(bytes) = p.memo_bytes.as_ref().filter(|b| !b.is_empty()) {
            fields.push(format!("memo{suffix}={}", memo_value(bytes)));
        }
    }
    format!("zcash:?{}", fields.join("&"))
}

/// One row of the several-recipients screen: who (an address or a saved
/// name), how much in ZEC, and an optional private note.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BatchRow {
    /// An address, or a saved name.
    pub to: String,
    /// ZEC as typed.
    pub amount: String,
    /// The private note.
    pub note: String,
    /// A note from a pasted request that is not text: kept byte for byte
    /// for as long as the note is not changed.
    pub note_bytes: Option<Vec<u8>>,
}

impl BatchRow {
    /// No address, amount or note.
    pub fn is_empty(&self) -> bool {
        self.to.trim().is_empty() && self.amount.trim().is_empty() && self.note.is_empty()
    }
}

/// The rows of a pasted request, to check or change before paying.
pub fn rows_from(payments: &[RequestPayment], name_for: impl Fn(&str) -> Option<String>) -> Vec<BatchRow> {
    payments
        .iter()
        .map(|p| BatchRow {
            to: name_for(&p.address).unwrap_or_else(|| p.address.clone()),
            amount: p.amount.as_deref().and_then(zats_of).map(zip321_amount).unwrap_or_default(),
            note: p.memo.clone().unwrap_or_default(),
            note_bytes: p.memo_bytes.clone(),
        })
        .collect()
}

/// Why rows cannot be paid. Row numbers start at 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowProblem {
    /// No rows filled in.
    Empty,
    /// More than [`MAX_PAYMENTS`].
    TooMany(usize),
    /// Row n has no address.
    NoAddress(usize),
    /// Row n is no valid address or saved name.
    BadAddress(usize),
    /// Row n has no valid amount.
    BadAmount(usize),
    /// Row n's note is longer than 512 bytes.
    LongNote(usize),
    /// Line n of an imported list, and why.
    Line(usize, String),
}

impl std::fmt::Display for RowProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => write!(f, "Add at least one recipient."),
            Self::TooMany(n) => write!(f, "That is {n} recipients; Lock it pays at most {MAX_PAYMENTS} in one go. Nothing was added."),
            Self::NoAddress(n) => write!(f, "Recipient {n} has no address."),
            Self::BadAddress(n) => write!(f, "Recipient {n} is not a valid Zcash address or a saved name."),
            Self::BadAmount(n) => write!(f, "Recipient {n}: enter the amount in ZEC as a number above zero, like 0.25 (at most 8 decimals)."),
            Self::LongNote(n) => write!(f, "Recipient {n}: the private note is too long (at most 512 bytes)."),
            Self::Line(n, why) => write!(f, "Line {n} of the list: {why} Nothing was added."),
        }
    }
}

/// ZEC typed in a row ("1.5" or "1,5"), as the one-recipient form reads it.
fn row_zats(text: &str) -> Option<u64> {
    parse_zec(text).ok()
}

/// What is wrong with this row, if anything; `None` for an empty row.
/// `resolve` turns a saved name into its address; `is_address` says whether
/// text is a valid Zcash address.
pub fn row_problem(
    row: &BatchRow,
    number: usize,
    resolve: &dyn Fn(&str) -> Option<String>,
    is_address: &dyn Fn(&str) -> bool,
) -> Option<RowProblem> {
    if row.is_empty() {
        return None;
    }
    let to = row.to.trim();
    if to.is_empty() {
        return Some(RowProblem::NoAddress(number));
    }
    if resolve(to).is_none() && !is_address(to) {
        return Some(RowProblem::BadAddress(number));
    }
    if row_zats(&row.amount).is_none() {
        return Some(RowProblem::BadAmount(number));
    }
    if row.note.len() > 512 {
        return Some(RowProblem::LongNote(number));
    }
    None
}

/// The payments the rows make, empty rows left out; every row checked.
pub fn request_from_rows(
    rows: &[BatchRow],
    resolve: &dyn Fn(&str) -> Option<String>,
    is_address: &dyn Fn(&str) -> bool,
) -> Result<Vec<RequestPayment>, RowProblem> {
    let filled: Vec<&BatchRow> = rows.iter().filter(|r| !r.is_empty()).collect();
    if filled.is_empty() {
        return Err(RowProblem::Empty);
    }
    if filled.len() > MAX_PAYMENTS {
        return Err(RowProblem::TooMany(filled.len()));
    }
    let mut payments = Vec::new();
    for (i, row) in filled.iter().enumerate() {
        if let Some(problem) = row_problem(row, i + 1, resolve, is_address) {
            return Err(problem);
        }
        let to = row.to.trim();
        let address = resolve(to).unwrap_or_else(|| to.to_owned());
        let note = row.note.trim();
        // A pasted note that is not text stays exactly as it came, as long
        // as it was not changed here.
        let bytes = row
            .note_bytes
            .clone()
            .filter(|b| memo_text(b) == row.note)
            .or_else(|| (!note.is_empty()).then(|| note.as_bytes().to_vec()));
        payments.push(RequestPayment {
            address,
            amount: Some(zip321_amount(row_zats(&row.amount).expect("checked above"))),
            memo: bytes.as_deref().map(memo_text),
            memo_bytes: bytes,
            label: None,
        });
    }
    Ok(payments)
}

/// Several recipients pasted at once into one field: a list with amounts
/// (one payment per line, as [`import_list`]), or only addresses, one per
/// line or separated by spaces, commas or semicolons. `None` when the text
/// is one recipient; a list that cannot be read is refused.
pub fn pasted(text: &str, is_address: &dyn Fn(&str) -> bool) -> Result<Option<Vec<BatchRow>>, RowProblem> {
    let t = text.trim();
    let lines: Vec<&str> = t.lines().filter(|l| !l.trim().is_empty()).collect();
    let tokens: Vec<&str> = t
        .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
        .map(|s| s.trim_matches('"'))
        .filter(|s| !s.is_empty())
        .collect();
    // Only addresses: each becomes a row, amounts to fill in (or Same amount).
    if tokens.len() > 1 && tokens.iter().all(|t| is_address(t)) {
        if tokens.len() > MAX_PAYMENTS {
            return Err(RowProblem::TooMany(tokens.len()));
        }
        return Ok(Some(tokens.into_iter().map(|t| BatchRow { to: t.to_owned(), ..Default::default() }).collect()));
    }
    // Several lines with amounts: read as a list, every line or none.
    if lines.len() > 1 {
        return import_list(t).map(Some);
    }
    Ok(None)
}

/// A list from a spreadsheet or typed by hand: one payment per line,
/// "address, amount, note" (the note is optional and may hold commas). Tab
/// or semicolon also separate; then the amount may use a decimal comma. A
/// first line naming the columns, empty lines and lines starting with # are
/// skipped. One bad line refuses the whole list.
pub fn import_list(text: &str) -> Result<Vec<BatchRow>, RowProblem> {
    let normal = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normal.split('\n').collect();
    let first_filled = lines.iter().position(|l| !l.trim().is_empty());
    let mut rows = Vec::new();
    for (i, raw) in lines.iter().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if rows.is_empty() && Some(i) == first_filled && line.to_lowercase().contains("address") {
            continue;
        }
        let separator = if line.contains('\t') { '\t' } else if line.contains(';') { ';' } else { ',' };
        let fields: Vec<String> = line
            .splitn(3, separator)
            .map(|f| f.trim().trim_matches('"').to_owned())
            .collect();
        if fields.len() < 2 || fields[0].is_empty() {
            return Err(RowProblem::Line(i + 1, "it needs an address and an amount, like \"u1…, 0.25\".".into()));
        }
        let amount = &fields[1];
        let zats = if separator == ',' && amount.contains(',') { None } else { row_zats(amount) };
        let Some(zats) = zats else {
            return Err(RowProblem::Line(i + 1, format!("\"{amount}\" is not an amount in ZEC above zero.")));
        };
        let note = fields.get(2).cloned().unwrap_or_default();
        // "u1…, 1,5" could be 1.5 ZEC, or 1 ZEC with the note "5": asked,
        // never guessed.
        if separator == ',' && !amount.contains('.') && !note.is_empty() && note.chars().all(|c| c.is_ascii_digit()) {
            return Err(RowProblem::Line(
                i + 1,
                format!("\"{amount},{note}\" is unclear. Write the amount with a dot ({amount}.{note}), or separate the columns with semicolons."),
            ));
        }
        if note.len() > 512 {
            return Err(RowProblem::Line(i + 1, "the note is longer than 512 bytes.".into()));
        }
        rows.push(BatchRow { to: fields[0].clone(), amount: zip321_amount(zats), note, note_bytes: None });
    }
    if rows.is_empty() {
        return Err(RowProblem::Empty);
    }
    if rows.len() > MAX_PAYMENTS {
        return Err(RowProblem::TooMany(rows.len()));
    }
    Ok(rows)
}

/// Why a checked request cannot be paid as it is. Payment numbers start at 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BatchProblem {
    /// Payment n is not to a valid mainnet address.
    BadAddress(usize),
    /// Payment n has a note but goes to a transparent address.
    NoteToPublic(usize),
    /// Payment n goes to a TEX address (two steps).
    Tex(usize),
    /// Payment n is not to a saved address, and only saved ones may be used.
    NotSaved(usize),
    /// The engine would need more than one transaction.
    SeveralTransactions,
}

impl std::fmt::Display for BatchProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadAddress(n) => write!(f, "Payment {n} in this request is not to a valid Zcash address. Nothing was sent."),
            Self::NoteToPublic(n) => write!(f, "Payment {n} has a private note but goes to a public (transparent) address, which cannot carry one. Nothing was sent."),
            Self::Tex(n) => write!(f, "Payment {n} goes to a TEX address, which takes two steps. Pay TEX addresses one at a time. Nothing was sent."),
            Self::NotSaved(n) => write!(f, "Payment {n} is not to a saved address, and only saved addresses can be used. Nothing was sent."),
            Self::SeveralTransactions => write!(f, "This request would need more than one transaction, so it could be paid only in part. Nothing was sent."),
        }
    }
}

/// What kind of mainnet address, if it is one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressKind {
    /// Shielded (Sapling or unified with a shielded receiver).
    Shielded,
    /// Transparent (t1, t3, or a unified address with only a transparent receiver).
    Transparent,
    /// TEX (tex1): two steps.
    Tex,
}

/// The kind of a mainnet address Lock it can pay, or `None`.
pub fn address_kind(address: &str) -> Option<AddressKind> {
    use zcash_keys::address::Address;
    match Address::decode(&zcash_protocol::consensus::MainNetwork, address.trim())? {
        Address::Tex(_) => Some(AddressKind::Tex),
        Address::Transparent(_) => Some(AddressKind::Transparent),
        Address::Sapling(_) => Some(AddressKind::Shielded),
        Address::Unified(ua) => Some(if ua.orchard().is_some() || ua.sapling().is_some() { AddressKind::Shielded } else { AddressKind::Transparent }),
    }
}

/// Checks every payment: a valid mainnet address, no note to a public
/// address, no TEX (two steps), and saved when only saved addresses may be
/// used. Payment numbers start at 1, as on the receipt.
pub fn check_batch(payments: &[RequestPayment], only_saved: bool, saved: &dyn Fn(&str) -> bool) -> Result<(), BatchProblem> {
    for (i, p) in payments.iter().enumerate() {
        let n = i + 1;
        let kind = address_kind(&p.address).ok_or(BatchProblem::BadAddress(n))?;
        if kind == AddressKind::Tex {
            return Err(BatchProblem::Tex(n));
        }
        if p.memo_bytes.as_ref().is_some_and(|b| !b.is_empty()) && kind == AddressKind::Transparent {
            return Err(BatchProblem::NoteToPublic(n));
        }
        if only_saved && !saved(&p.address) {
            return Err(BatchProblem::NotSaved(n));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addresses(b: &[RequestPayment]) -> Vec<&str> {
        b.iter().map(|p| p.address.as_str()).collect()
    }

    fn amounts(b: &[RequestPayment]) -> Vec<u64> {
        b.iter().map(|p| p.amount.as_deref().and_then(zats_of).unwrap_or(0)).collect()
    }

    /// Lock it Mac's testBatchRequestsAreReadInFullOrRefused, case by case.
    #[test]
    fn batch_requests_are_read_in_full_or_refused() {
        // Numbered 1 to 3 (as tested in the app on 30 Nov 2026).
        let b = batch_from("zcash:?address.1=u1a&amount.1=0.0001&address.2=u1b&amount.2=0.0002&address.3=u1c&amount.3=0.0003").unwrap().unwrap();
        assert_eq!(addresses(&b), ["u1a", "u1b", "u1c"]);
        assert_eq!(amounts(&b), [10_000, 20_000, 30_000]);
        assert_eq!(amounts(&b).iter().sum::<u64>(), 60_000);
        // The first without a number, then .2 and .3, in any order of fields.
        let c = batch_from("zcash:?amount.3=3&address.2=u1b&address=u1a&amount=1&amount.2=2&address.3=u1c").unwrap().unwrap();
        assert_eq!(addresses(&c), ["u1a", "u1b", "u1c"]);
        assert_eq!(amounts(&c), [100_000_000, 200_000_000, 300_000_000]);
        // The address before "?" is the first payment.
        assert_eq!(batch_from("zcash:u1a?amount=1&address.2=u1b&amount.2=2").unwrap().unwrap().len(), 2);
        // One recipient is the normal Send form, not a batch.
        assert_eq!(batch_from("zcash:u1a?amount=1").unwrap(), None);
        assert_eq!(batch_from("zcash:?address.4=u1a&amount.4=1").unwrap(), None);

        // Rebuilt for the engine from what was read; the note's bytes unchanged.
        let memo = batch_from("zcash:?address=u1a&amount=1&memo=SGVsbG8&address.7=u1b&amount.7=0.5&label.7=Bob").unwrap().unwrap();
        assert_eq!(rebuilt_uri(&memo), "zcash:?address=u1a&amount=1&memo=SGVsbG8&address.2=u1b&amount.2=0.5");
        assert_eq!(memo[0].memo.as_deref(), Some("Hello"));
        assert_eq!(memo[1].label.as_deref(), Some("Bob"));
        let raw = batch_from("zcash:?address=u1a&amount=1&memo=_w&address.2=u1b&amount.2=1").unwrap().unwrap();
        assert_eq!(raw[0].memo_bytes.as_deref(), Some(&[0xFF][..]));
        assert_eq!(raw[0].memo.as_deref(), Some(NOT_TEXT));
        assert!(rebuilt_uri(&raw).contains("memo=_w"));
        assert_eq!(batch_from(&rebuilt_uri(&raw)).unwrap().unwrap()[0].memo_bytes.as_deref(), Some(&[0xFF][..]));

        let refused = |text: &str, problem: RequestProblem| assert_eq!(batch_from(text), Err(problem), "{text}");
        refused("zcash:?address=u1a&amount=1&address.2=u1b", RequestProblem::MissingAmount(2));
        refused("zcash:?address=u1a&amount=1&amount.2=2", RequestProblem::NoAddressIn(2));
        refused("zcash:?address=u1a&amount=1&address.02=u1b&amount.02=1", RequestProblem::BadIndex);
        refused("zcash:?address=u1a&amount=1&address.0=u1b&amount.0=1", RequestProblem::BadIndex);
        refused("zcash:?address=u1a&amount=1&address.10000=u1b&amount.10000=1", RequestProblem::BadIndex);
        refused("zcash:?address=u1a&amount=1&address.2=u1b&amount.2=1&amount.2=5", RequestProblem::Repeated);
        refused("zcash:?address=u1a&amount=1&address.2=u1b&amount.2=0", RequestProblem::BadAmount);
        refused("zcash:?address=u1a&amount=1&address.2=u1b&amount.2=1&memo.2=%%%", RequestProblem::BadMemo);
        refused("zcash:?address=u1a&amount=1&address.2=u1b&amount.2=1&req-x.2=1", RequestProblem::Unsupported);
        refused("zcash:u1a?address=u1b&amount=1&address.2=u1c&amount.2=1", RequestProblem::Repeated);
        let many: Vec<String> = (1..=51).map(|i| format!("address.{i}=u1x{i}&amount.{i}=1")).collect();
        refused(&format!("zcash:?{}", many.join("&")), RequestProblem::TooMany(51));
        let fifty: Vec<String> = (1..=50).map(|i| format!("address.{i}=u1x{i}&amount.{i}=1")).collect();
        assert_eq!(batch_from(&format!("zcash:?{}", fifty.join("&"))).unwrap().unwrap().len(), 50);
        // More decimals than ZEC has, and a memo over 512 bytes.
        refused("zcash:?address=u1a&amount=1&address.2=u1b&amount.2=0.000000001", RequestProblem::BadAmount);
        let long = memo_value(&[b'a'; 513]);
        refused(&format!("zcash:?address=u1a&amount=1&address.2=u1b&amount.2=1&memo.2={long}"), RequestProblem::BadMemo);
        // Every row is checked before the engine is asked: numbers from 1.
        assert_eq!(check_batch(&b, false, &|_| true), Err(BatchProblem::BadAddress(1)));
    }

    /// Lock it Mac's testBatchRowsListsAndImports.
    #[test]
    fn batch_rows_lists_and_imports() {
        let is_address = |s: &str| s.starts_with("u1") && s.len() > 3;
        let resolve = |s: &str| (s.to_lowercase() == "bob").then(|| "u1bob".to_owned());
        // Rows: a saved name, a decimal comma, empty rows left out.
        let rows = vec![
            BatchRow { to: "u1aaa".into(), amount: "0.5".into(), note: "Rent".into(), note_bytes: None },
            BatchRow::default(),
            BatchRow { to: "Bob".into(), amount: "1,25".into(), ..Default::default() },
        ];
        let paid = request_from_rows(&rows, &resolve, &is_address).unwrap();
        assert_eq!(addresses(&paid), ["u1aaa", "u1bob"]);
        assert_eq!(amounts(&paid), [50_000_000, 125_000_000]);
        assert_eq!(rebuilt_uri(&paid), format!("zcash:?address=u1aaa&amount=0.5&memo={}&address.2=u1bob&amount.2=1.25", memo_value(b"Rent")));
        // A wrong row is named by its number among the filled rows.
        let bad = vec![rows[0].clone(), BatchRow { to: "nobody".into(), amount: "1".into(), ..Default::default() }];
        assert_eq!(request_from_rows(&bad, &resolve, &is_address), Err(RowProblem::BadAddress(2)));
        let zero = vec![BatchRow { to: "u1aaa".into(), amount: "0".into(), ..Default::default() }];
        assert_eq!(request_from_rows(&zero, &resolve, &is_address), Err(RowProblem::BadAmount(1)));
        assert_eq!(request_from_rows(&[BatchRow::default()], &resolve, &is_address), Err(RowProblem::Empty));
        // A pasted note that is not text stays byte for byte, until changed.
        let kept = BatchRow { to: "u1aaa".into(), amount: "1".into(), note: NOT_TEXT.into(), note_bytes: Some(vec![0xFF]) };
        assert_eq!(request_from_rows(&[kept.clone()], &resolve, &is_address).unwrap()[0].memo_bytes, Some(vec![0xFF]));
        let changed = BatchRow { note: "Hi".into(), ..kept };
        assert_eq!(request_from_rows(&[changed], &resolve, &is_address).unwrap()[0].memo_bytes, Some(b"Hi".to_vec()));

        // Pasting: only addresses, any separator; one address is no list.
        let three = pasted("u1aaa\nu1bbb, u1ccc;u1ddd", &is_address).unwrap().unwrap();
        assert_eq!(three.iter().map(|r| r.to.as_str()).collect::<Vec<_>>(), ["u1aaa", "u1bbb", "u1ccc", "u1ddd"]);
        assert_eq!(pasted("u1aaa", &is_address).unwrap(), None);
        // Lines with amounts are an imported list.
        let list = pasted("u1aaa, 0.1\nu1bbb, 0.2, Thanks, really", &is_address).unwrap().unwrap();
        assert_eq!(list[1].note, "Thanks, really");

        // Import: header, comments, empty lines skipped; tab and semicolon.
        let imported = import_list("address,amount,note\n\n# March\nu1aaa, 0.1, Rent\nu1bbb\t0,25\nu1ccc; 1,5; Bonus\n").unwrap();
        assert_eq!(imported.len(), 3);
        assert_eq!(imported[1].amount, "0.25");
        assert_eq!(imported[2].amount, "1.5");
        assert_eq!(imported[2].note, "Bonus");
        // One bad line refuses the whole list, with its line number.
        assert_eq!(
            import_list("u1aaa, 0.1\nu1bbb, abc"),
            Err(RowProblem::Line(2, "\"abc\" is not an amount in ZEC above zero.".into()))
        );
        assert!(matches!(import_list("u1aaa"), Err(RowProblem::Line(1, _))));
        // "u1…, 1,5": 1.5 ZEC or 1 ZEC with the note "5"? Asked, never guessed.
        match import_list("u1aaa, 1,5") {
            Err(RowProblem::Line(1, why)) => assert!(why.contains("is unclear"), "{why}"),
            other => panic!("{other:?}"),
        }
        let many: String = (0..51).map(|i| format!("u1x{i}, 1\n")).collect();
        assert_eq!(import_list(&many), Err(RowProblem::TooMany(51)));
    }

    /// Every payment checked against real address kinds before the engine is
    /// asked (WalletEngine.checkBatch).
    #[test]
    fn every_payment_is_checked_by_address_kind() {
        use zcash_address::{ToAddress as _, ZcashAddress};
        use zcash_protocol::consensus::NetworkType;
        let t1 = ZcashAddress::from_transparent_p2pkh(NetworkType::Main, [7; 20]).encode();
        let tex = ZcashAddress::from_tex(NetworkType::Main, [7; 20]).encode();
        let shielded = {
            use secrecy::ExposeSecret as _;
            let seed = crate::phrase_to_seed(&crate::new_phrase()).unwrap();
            let usk = zcash_keys::keys::UnifiedSpendingKey::from_seed(
                &zcash_protocol::consensus::MainNetwork,
                seed.expose_secret(),
                zip32::AccountId::ZERO,
            )
            .unwrap();
            let (ua, _) = usk
                .to_unified_full_viewing_key()
                .default_address(zcash_keys::keys::UnifiedAddressRequest::SHIELDED)
                .unwrap();
            ua.encode(&zcash_protocol::consensus::MainNetwork)
        };
        assert_eq!(address_kind(&t1), Some(AddressKind::Transparent));
        assert_eq!(address_kind(&tex), Some(AddressKind::Tex));
        assert_eq!(address_kind(&shielded), Some(AddressKind::Shielded));
        assert_eq!(address_kind("u1nope"), None);
        let pay = |address: &str, note: Option<&[u8]>| RequestPayment {
            address: address.to_owned(),
            amount: Some("0.1".into()),
            memo: note.map(memo_text),
            memo_bytes: note.map(|n| n.to_vec()),
            label: None,
        };
        assert_eq!(check_batch(&[pay(&shielded, Some(b"hi")), pay(&t1, None)], false, &|_| true), Ok(()));
        assert_eq!(check_batch(&[pay(&shielded, None), pay(&t1, Some(b"hi"))], false, &|_| true), Err(BatchProblem::NoteToPublic(2)));
        assert_eq!(check_batch(&[pay(&shielded, None), pay(&tex, None)], false, &|_| true), Err(BatchProblem::Tex(2)));
        assert_eq!(check_batch(&[pay(&shielded, None), pay(&t1, None)], true, &|a| a == shielded), Err(BatchProblem::NotSaved(2)));
    }

    #[test]
    fn base64url_and_amounts_round_trip() {
        for bytes in [&b""[..], b"H", b"He", b"Hel", b"Hello", &[0xFF], &[0, 1, 2, 254, 255]] {
            assert_eq!(memo_bytes(&memo_value(bytes)).as_deref(), Some(bytes));
        }
        assert_eq!(memo_value(b"Hello"), "SGVsbG8");
        assert_eq!(memo_bytes("SGVsbG8="), Some(b"Hello".to_vec()));
        assert_eq!(memo_bytes("%%%"), None);
        assert_eq!(zip321_amount(10_000), "0.0001");
        assert_eq!(zip321_amount(100_000_000), "1");
        assert_eq!(zip321_amount(123_456_789), "1.23456789");
        // A label: percent-decoded, never a panic on odd bytes.
        let p = parse_all("zcash:u1a?amount=1&label=Caf%C3%A9%2").unwrap();
        assert_eq!(p[0].label.as_deref(), Some("Café%2"));
        assert!(parse_all("zcash:u1a?amount=1&label=%é1").is_ok());
    }
}
