//! NU8 Phase 1: learning NU8's height before it activates.
//!
//! Behind a switch that is on only in debug builds; release builds never ask.
//!
//! - Allowlisted: only an upgrade named "NU8" (any case) counts.
//! - Forward-only: its height must be after NU7 (3,543,405).
//! - Stateless: asked at send time only; nothing is stored, no database change.
//! - Own node first: with Go Max on and read from, the node decides alone.
//! - Otherwise 2-of-3 public servers from independent operators, each over
//!   its own Tor circuit. One server alone is ignored; servers naming
//!   different heights change nothing, and say so.
//! - With an agreed height, sending pauses from 40 blocks before it.
//!
//! Building NU8 payments (BranchId::Nu8) waits for zcash_protocol 0.12.

use std::future::Future;

/// The switch: on in debug builds only.
pub const ENABLED: bool = cfg!(debug_assertions);

/// NU7's mainnet activation height.
pub const NU7_HEIGHT: u32 = 3_543_405;

/// Sending pauses this many blocks before an agreed NU8 height.
pub const PAUSE_BEFORE: u32 = 40;

/// The three public servers, one per operator: (host, operator for the debug line).
pub const QUORUM: [(&str, &str); 3] =
    [("zec.rocks", "ZecRocks"), ("eu.zec.stardust.rest", "ChainSafe"), ("rpc.fastz.cash", "Zcash Labs")];

/// What one source said about the next upgrade.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// No NU8 pending (or nothing that passes the allowlist).
    Nothing,
    /// NU8 pending at this height.
    Nu8At(u32),
    /// The source did not answer.
    NoAnswer,
}

/// Reads one source's "next pending upgrade": allowlisted and forward-only.
pub fn said(name: &str, height: u64) -> Said {
    let Ok(height) = u32::try_from(height) else { return Said::Nothing };
    if name.trim().eq_ignore_ascii_case("nu8") && height > NU7_HEIGHT {
        Said::Nu8At(height)
    } else {
        Said::Nothing
    }
}

/// What the sources add up to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Send as now.
    AsNow,
    /// NU8 agreed at this height.
    Nu8At(u32),
    /// Public servers named different heights: nothing changes.
    Disagree,
}

/// Own node first; without its answer, 2-of-3 public servers.
pub fn decide(own: Option<Said>, public: &[Said]) -> Decision {
    match own {
        Some(Said::Nothing) => return Decision::AsNow,
        Some(Said::Nu8At(height)) => return Decision::Nu8At(height),
        Some(Said::NoAnswer) | None => {}
    }
    let heights: Vec<u32> = public.iter().filter_map(|s| if let Said::Nu8At(h) = s { Some(*h) } else { None }).collect();
    if let Some(agreed) = heights.iter().find(|h| heights.iter().filter(|o| o == h).count() >= 2) {
        return Decision::Nu8At(*agreed);
    }
    if heights.len() >= 2 {
        Decision::Disagree
    } else {
        Decision::AsNow
    }
}

/// Whether sending pauses at `tip` under `decision`.
pub fn pauses(decision: Decision, tip: u32) -> bool {
    matches!(decision, Decision::Nu8At(height) if tip.saturating_add(PAUSE_BEFORE) >= height)
}

/// Asks the sources only when the switch is on. `ask` gives the own node's
/// answer (if read from) and each public operator's.
pub async fn check<F, Fut>(enabled: bool, ask: F) -> Option<(Decision, String)>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = (Option<Said>, Vec<(&'static str, Said)>)>,
{
    if !enabled {
        return None;
    }
    let (own, public) = ask().await;
    let said: Vec<Said> = public.iter().map(|(_, s)| *s).collect();
    let decision = decide(own, &said);
    Some((decision, debug_line(own, &public, decision)))
}

fn word(said: Said) -> String {
    match said {
        Said::Nothing => "no NU8".into(),
        Said::Nu8At(h) => format!("NU8 at {h}"),
        Said::NoAnswer => "no answer".into(),
    }
}

/// One line for the debug log: what each source said. Operators, no hosts.
pub fn debug_line(own: Option<Said>, public: &[(&str, Said)], decision: Decision) -> String {
    let mut parts = Vec::new();
    if let Some(own) = own {
        parts.push(format!("own node: {}", word(own)));
    }
    parts.extend(public.iter().map(|(who, s)| format!("{who}: {}", word(*s))));
    let verdict = match decision {
        Decision::AsNow => "sending as now".to_owned(),
        Decision::Nu8At(h) => format!("NU8 agreed at {h}"),
        Decision::Disagree => "servers name different NU8 heights; nothing changes".to_owned(),
    };
    format!("NU8 check · {} · {verdict}", parts.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: u32 = 3_760_000;

    #[test]
    fn only_nu8_after_nu7_counts() {
        assert_eq!(said("NU8", H.into()), Said::Nu8At(H));
        assert_eq!(said("nu8", H.into()), Said::Nu8At(H));
        assert_eq!(said(" Nu8 ", H.into()), Said::Nu8At(H));
        assert_eq!(said("NU9", H.into()), Said::Nothing, "allowlist");
        assert_eq!(said("NU7.1", H.into()), Said::Nothing, "allowlist");
        assert_eq!(said("", 0), Said::Nothing);
        assert_eq!(said("NU8", NU7_HEIGHT.into()), Said::Nothing, "forward-only");
        assert_eq!(said("NU8", 1_000_000), Said::Nothing, "forward-only");
        assert_eq!(said("NU8", u64::MAX), Said::Nothing);
    }

    #[test]
    fn no_nu8_sends_as_now() {
        let d = decide(None, &[Said::Nothing; 3]);
        assert_eq!(d, Decision::AsNow);
        assert!(!pauses(d, 3_700_000));
    }

    #[test]
    fn a_quorum_agrees_and_sending_pauses_40_blocks_before() {
        let d = decide(None, &[Said::Nu8At(H), Said::Nu8At(H), Said::Nothing]);
        assert_eq!(d, Decision::Nu8At(H));
        assert!(!pauses(d, H - 41));
        assert!(pauses(d, H - 40));
        assert!(pauses(d, H + 5));
        assert_eq!(decide(None, &[Said::Nu8At(H), Said::NoAnswer, Said::Nu8At(H)]), Decision::Nu8At(H));
    }

    #[test]
    fn one_lying_server_is_ignored() {
        assert_eq!(decide(None, &[Said::Nu8At(H), Said::Nothing, Said::Nothing]), Decision::AsNow);
        assert_eq!(decide(None, &[Said::Nu8At(H), Said::NoAnswer, Said::NoAnswer]), Decision::AsNow);
        assert_eq!(decide(None, &[Said::Nothing, Said::Nu8At(3_600_000), Said::Nothing]), Decision::AsNow);
    }

    #[test]
    fn servers_naming_different_heights_change_nothing() {
        let d = decide(None, &[Said::Nu8At(H), Said::Nu8At(H + 100), Said::Nothing]);
        assert_eq!(d, Decision::Disagree);
        assert!(!pauses(d, H));
        let d = decide(None, &[Said::Nu8At(H), Said::Nu8At(H + 1), Said::Nu8At(H + 2)]);
        assert_eq!(d, Decision::Disagree);
        assert!(debug_line(None, &[("A", Said::Nu8At(H)), ("B", Said::Nu8At(H + 1))], d).contains("nothing changes"));
    }

    #[test]
    fn the_own_node_decides_alone() {
        let quorum = [Said::Nu8At(H); 3];
        assert_eq!(decide(Some(Said::Nothing), &quorum), Decision::AsNow, "the node outvotes the servers");
        assert_eq!(decide(Some(Said::Nu8At(H)), &[Said::Nothing; 3]), Decision::Nu8At(H), "no quorum needed");
        assert_eq!(decide(Some(Said::NoAnswer), &quorum), Decision::Nu8At(H), "silent node: the servers decide");
    }

    #[test]
    fn the_switch_off_asks_nothing() {
        let asked = std::sync::atomic::AtomicBool::new(false);
        let out = futures_executor_block_on(check(false, || async {
            asked.store(true, std::sync::atomic::Ordering::SeqCst);
            (None, vec![])
        }));
        assert!(out.is_none());
        assert!(!asked.load(std::sync::atomic::Ordering::SeqCst));
        let (d, line) = futures_executor_block_on(check(true, || async {
            (None, vec![("ZecRocks", Said::Nu8At(H)), ("ChainSafe", Said::Nu8At(H)), ("Zcash Labs", Said::NoAnswer)])
        }))
        .unwrap();
        assert_eq!(d, Decision::Nu8At(H));
        assert_eq!(line, format!("NU8 check · ZecRocks: NU8 at {H} · ChainSafe: NU8 at {H} · Zcash Labs: no answer · NU8 agreed at {H}"));
    }

    #[test]
    fn release_builds_keep_the_switch_off() {
        assert_eq!(ENABLED, cfg!(debug_assertions));
    }

    #[test]
    fn the_quorum_has_three_operators_and_no_host_in_the_debug_line() {
        let operators: std::collections::HashSet<_> = QUORUM.iter().map(|(_, o)| *o).collect();
        assert_eq!(operators.len(), 3);
        let line = debug_line(Some(Said::Nothing), &QUORUM.map(|(_, o)| (o, Said::Nothing)), Decision::AsNow);
        for (host, _) in QUORUM {
            assert!(!line.contains(host), "{line}");
        }
    }

    fn futures_executor_block_on<F: Future>(f: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
    }
}
