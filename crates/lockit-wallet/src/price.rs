//! The value of a balance: how Lock it gets the ZEC price (docs/PRICE.md,
//! shared with Lock it Mac build 17, PriceFeed.swift).
//!
//! Each round asks two different sources, picked at random among those that
//! offer the chosen currency, and accepts a price only when they agree within
//! 2% (their average). If they disagree, a third decides. A source that
//! refuses is skipped for an hour. The same question from every Lock it: all
//! currencies a source offers, so no source learns which one was chosen.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// A price source. None needs an account or a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Source {
    /// api.coinpaprika.com: USD, EUR, BTC.
    CoinPaprika,
    /// api.kraken.com: USD, EUR (no ZEC/BTC pair).
    Kraken,
    /// api.coinbase.com: USD, EUR, BTC.
    Coinbase,
    /// api.coingecko.com: USD, EUR, BTC (often refuses Tor exits).
    CoinGecko,
}

/// Every source, in the spec's order.
pub const SOURCES: [Source; 4] = [Source::CoinPaprika, Source::Kraken, Source::Coinbase, Source::CoinGecko];

/// Two answers must agree within this share.
pub const AGREE_WITHIN: f64 = 0.02;

/// A source that refused is skipped for this long (seconds).
pub const SKIP_SECONDS: i64 = 60 * 60;

impl Source {
    /// Its name, as shown in Settings › Display.
    pub fn name(self) -> &'static str {
        match self {
            Self::CoinPaprika => "CoinPaprika",
            Self::Kraken => "Kraken",
            Self::Coinbase => "Coinbase",
            Self::CoinGecko => "CoinGecko",
        }
    }

    /// The request: the same for every Lock it.
    pub fn url(self) -> &'static str {
        match self {
            Self::CoinPaprika => "https://api.coinpaprika.com/v1/tickers/zec-zcash?quotes=USD,EUR,BTC",
            Self::Kraken => "https://api.kraken.com/0/public/Ticker?pair=ZECUSD,ZECEUR",
            Self::Coinbase => "https://api.coinbase.com/v2/exchange-rates?currency=ZEC",
            Self::CoinGecko => "https://api.coingecko.com/api/v3/simple/price?ids=zcash&vs_currencies=usd,eur,btc",
        }
    }

    /// Whether it offers this currency ("usd", "eur", "btc"). Kraken has no ZEC/BTC pair.
    pub fn offers(self, currency: &str) -> bool {
        !(self == Self::Kraken && currency == "btc")
    }

    /// The rates in its answer ("usd", "eur", "btc" -> price of 1 ZEC).
    pub fn rates(self, json: &serde_json::Value) -> Option<HashMap<String, f64>> {
        let mut out = HashMap::new();
        let mut put = |k: &str, v: Option<f64>| {
            if let Some(v) = v.filter(|v| v.is_finite() && *v > 0.0) {
                out.insert(k.to_owned(), v);
            }
        };
        let num = |v: Option<&serde_json::Value>| -> Option<f64> {
            let v = v?;
            v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        };
        match self {
            Self::CoinPaprika => {
                let quotes = json.get("quotes")?;
                for (k, c) in [("usd", "USD"), ("eur", "EUR"), ("btc", "BTC")] {
                    put(k, num(quotes.get(c).and_then(|q| q.get("price"))));
                }
            }
            Self::Kraken => {
                if json.get("error").and_then(|e| e.as_array()).is_some_and(|e| !e.is_empty()) {
                    return None;
                }
                let result = json.get("result")?.as_object()?;
                for (pair, info) in result {
                    // "c" is the last trade [price, volume].
                    let price = num(info.get("c").and_then(|c| c.get(0)));
                    if pair.ends_with("USD") {
                        put("usd", price);
                    } else if pair.ends_with("EUR") {
                        put("eur", price);
                    }
                }
            }
            Self::Coinbase => {
                let rates = json.get("data")?.get("rates")?;
                for (k, c) in [("usd", "USD"), ("eur", "EUR"), ("btc", "BTC")] {
                    put(k, num(rates.get(c)));
                }
            }
            Self::CoinGecko => {
                let zcash = json.get("zcash")?;
                for k in ["usd", "eur", "btc"] {
                    put(k, num(zcash.get(k)));
                }
            }
        }
        (!out.is_empty()).then_some(out)
    }
}

/// An accepted price: the average of two sources that agreed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Accepted {
    /// Price of 1 ZEC per currency.
    pub rates: HashMap<String, f64>,
    /// The two sources that agreed.
    pub sources: [Source; 2],
    /// When (Unix seconds).
    pub at: i64,
    /// Asked over Tor.
    pub over_tor: bool,
}

/// Whether two prices agree within [`AGREE_WITHIN`].
pub fn agree(a: f64, b: f64) -> bool {
    a > 0.0 && b > 0.0 && (a - b).abs() / ((a + b) / 2.0) <= AGREE_WITHIN
}

/// The average of two answers, for every currency both give.
fn average(a: &HashMap<String, f64>, b: &HashMap<String, f64>) -> HashMap<String, f64> {
    a.iter().filter_map(|(k, x)| b.get(k).map(|y| (k.clone(), (x + y) / 2.0))).collect()
}

/// The sources to ask this round for `currency`, in order, at random: those
/// that offer it and are not skipped. `random` gives a number in 0..n.
pub fn pick(currency: &str, skipped: &dyn Fn(Source) -> bool, random: &mut dyn FnMut(usize) -> usize) -> Vec<Source> {
    let mut left: Vec<Source> = SOURCES.into_iter().filter(|s| s.offers(currency) && !skipped(*s)).collect();
    let mut order = Vec::new();
    while !left.is_empty() {
        let i = random(left.len()) % left.len();
        order.push(left.remove(i));
    }
    order
}

/// One round: ask the first two of `order`, then a third if they disagree.
/// `ask` returns a source's rates, or `None` when it refused (then it is
/// reported in the second value, to skip for an hour). Nothing is accepted
/// unless two answers agree on `currency`.
pub fn round(
    currency: &str,
    order: &[Source],
    ask: &mut dyn FnMut(Source) -> Option<HashMap<String, f64>>,
) -> (Option<([Source; 2], HashMap<String, f64>)>, Vec<Source>) {
    let mut answers: Vec<(Source, HashMap<String, f64>)> = Vec::new();
    let mut refused = Vec::new();
    let mut asked = 0;
    for &source in order {
        // Two to start with; a third only when two answered and disagree.
        if asked >= 2 && answers.len() >= 2 {
            let (a, b) = (&answers[0], &answers[1]);
            if let (Some(x), Some(y)) = (a.1.get(currency), b.1.get(currency)) {
                if agree(*x, *y) {
                    break;
                }
            }
            if asked >= 3 {
                break;
            }
        }
        asked += 1;
        match ask(source) {
            Some(rates) if rates.contains_key(currency) => answers.push((source, rates)),
            _ => refused.push(source),
        }
        if asked >= 3 && answers.len() >= 2 {
            break;
        }
    }
    for i in 0..answers.len() {
        for j in i + 1..answers.len() {
            let (a, b) = (&answers[i], &answers[j]);
            if agree(a.1[currency], b.1[currency]) {
                return (Some(([a.0, b.0], average(&a.1, &b.1))), refused);
            }
        }
    }
    (None, refused)
}

/// The line under the balance: "≈ $751.07", older than an hour with a muted
/// age ("· 3 h ago"). `None` before the first accepted price.
pub fn age_text(at: i64, now: i64) -> Option<String> {
    let minutes = (now - at).max(0) / 60;
    if minutes <= 60 {
        return None;
    }
    let hours = minutes / 60;
    Some(if hours < 48 { format!("{hours} h ago") } else { format!("{} days ago", hours / 24) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(s: &str) -> serde_json::Value {
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn every_source_is_read() {
        let p = Source::CoinPaprika
            .rates(&json(r#"{"quotes":{"USD":{"price":751.07},"EUR":{"price":690.2},"BTC":{"price":0.0081}}}"#))
            .unwrap();
        assert_eq!((p["usd"], p["eur"], p["btc"]), (751.07, 690.2, 0.0081));
        let k = Source::Kraken
            .rates(&json(r#"{"error":[],"result":{"XZECZUSD":{"c":["750.10","1.2"]},"XZECZEUR":{"c":["689.5","0.3"]}}}"#))
            .unwrap();
        assert_eq!((k["usd"], k["eur"], k.get("btc")), (750.10, 689.5, None));
        assert!(Source::Kraken.rates(&json(r#"{"error":["EQuery:Unknown asset pair"],"result":{}}"#)).is_none());
        let c = Source::Coinbase
            .rates(&json(r#"{"data":{"currency":"ZEC","rates":{"USD":"751.5","EUR":"690.0","BTC":"0.00812"}}}"#))
            .unwrap();
        assert_eq!((c["usd"], c["btc"]), (751.5, 0.00812));
        let g = Source::CoinGecko.rates(&json(r#"{"zcash":{"usd":751.0,"eur":690.1,"btc":0.0081}}"#)).unwrap();
        assert_eq!(g["eur"], 690.1);
        // A refusal page or an empty answer gives nothing.
        assert!(Source::CoinGecko.rates(&json(r#"{"status":{"error_code":429}}"#)).is_none());
        assert!(Source::Coinbase.rates(&json(r#"{"data":{"rates":{"USD":"0"}}}"#)).is_none());
        assert!(!Source::Kraken.offers("btc") && Source::Kraken.offers("usd"));
    }

    #[test]
    fn two_must_agree_within_two_percent() {
        assert!(agree(100.0, 101.9));
        assert!(!agree(100.0, 103.0));
        let a: HashMap<String, f64> = [("usd".into(), 100.0), ("eur".into(), 90.0)].into();
        let b: HashMap<String, f64> = [("usd".into(), 101.0), ("eur".into(), 91.0)].into();
        let far: HashMap<String, f64> = [("usd".into(), 140.0)].into();
        let order = [Source::Coinbase, Source::Kraken, Source::CoinGecko];

        // Two agree: their average; only two asked.
        let mut asked = Vec::new();
        let (ok, refused) = round("usd", &order, &mut |s| {
            asked.push(s);
            Some(if s == Source::Coinbase { a.clone() } else { b.clone() })
        });
        let (sources, rates) = ok.unwrap();
        assert_eq!(sources, [Source::Coinbase, Source::Kraken]);
        assert_eq!(rates["usd"], 100.5);
        assert_eq!(asked.len(), 2);
        assert!(refused.is_empty());

        // They disagree: a third decides.
        let (ok, _) = round("usd", &order, &mut |s| Some(match s {
            Source::Coinbase => a.clone(),
            Source::Kraken => far.clone(),
            _ => b.clone(),
        }));
        assert_eq!(ok.unwrap().0, [Source::Coinbase, Source::CoinGecko]);

        // Nobody agrees, or only one answers: nothing new.
        let (ok, _) = round("usd", &order, &mut |s| Some(if s == Source::Kraken { far.clone() } else if s == Source::Coinbase { a.clone() } else { [("usd".into(), 200.0)].into() }));
        assert!(ok.is_none());
        let (ok, refused) = round("usd", &order, &mut |s| (s == Source::Coinbase).then(|| a.clone()));
        assert!(ok.is_none());
        assert_eq!(refused, [Source::Kraken, Source::CoinGecko]);
    }

    #[test]
    fn the_pick_is_random_among_those_offering_the_currency() {
        let mut first = |_: usize| 0;
        assert_eq!(pick("usd", &|_| false, &mut first), SOURCES.to_vec());
        assert!(!pick("btc", &|_| false, &mut first).contains(&Source::Kraken));
        assert!(!pick("usd", &|s| s == Source::CoinGecko, &mut first).contains(&Source::CoinGecko));
        let mut last = |n: usize| n - 1;
        assert_eq!(pick("usd", &|_| false, &mut last)[0], Source::CoinGecko);
    }

    #[test]
    fn an_old_price_shows_its_age() {
        let now = 1_800_000_000;
        assert_eq!(age_text(now - 30 * 60, now), None);
        assert_eq!(age_text(now - 3 * 3600, now).as_deref(), Some("3 h ago"));
        assert_eq!(age_text(now - 3 * 86_400, now).as_deref(), Some("3 days ago"));
    }
}
