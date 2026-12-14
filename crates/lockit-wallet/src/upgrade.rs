//! The NU8 safety net.
//!
//! Every sync round compares the server's consensus branch with the one this
//! engine expects at the server's tip. When the network has moved on to NU8
//! and this engine does not know NU8 yet, syncing goes on (compact blocks
//! still scan) but sending pauses until a Zecky update. Only NU8's branch ID
//! is accepted this way; any other mismatch stops syncing, as before on the
//! Mac. The flag lives in memory only and clears once the branches match.

use std::sync::atomic::{AtomicBool, Ordering};

use zcash_protocol::consensus::{BlockHeight, BranchId, MainNetwork};

/// NU8's consensus branch ID (ZIP 200 registry).
pub const NU8_BRANCH_ID: u32 = 0x42E1_3092;

/// NU8 on Mainnet (official since 14 Dec 2026: Zakura 1.10.0 and
/// zcash_protocol 0.12.0). From here sending pauses even if a server still
/// reports NU7 (for example our Zaino, whose libraries don't know NU8).
pub const NU8_MAINNET_HEIGHT: u32 = 3_685_000;

static UPGRADE_AHEAD: AtomicBool = AtomicBool::new(false);

/// Whether the network has upgraded to NU8 ahead of this engine. In memory only.
pub fn upgrade_ahead() -> bool {
    UPGRADE_AHEAD.load(Ordering::SeqCst)
}

fn set_upgrade_ahead(on: bool) {
    UPGRADE_AHEAD.store(on, Ordering::SeqCst);
}

/// What the server's branch means for this engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BranchCheck {
    /// The server is on the branch this engine expects.
    Match,
    /// The server is on NU8 and this engine's newest upgrade is behind it:
    /// keep syncing, pause sending.
    UpgradeAhead,
    /// Anything else: stop syncing.
    Mismatch {
        /// The server's branch ID.
        server: u32,
        /// The branch this engine expects at the server's tip.
        ours: u32,
    },
}

/// The newest upgrade this engine knows on mainnet.
fn newest_known() -> BranchId {
    BranchId::for_height(&MainNetwork, BlockHeight::from_u32(u32::MAX))
}

/// Reads a branch ID as the server writes it ("77190ad9", maybe with "0x").
pub fn parse_branch(text: &str) -> Option<u32> {
    let text = text.trim();
    let hex = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")).unwrap_or(text);
    if hex.is_empty() || hex.len() > 8 {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}

/// Compares the server's branch at its tip with this engine's.
pub fn judge(server_branch: u32, server_tip: u32) -> BranchCheck {
    let ours = BranchId::for_height(&MainNetwork, BlockHeight::from_u32(server_tip));
    let ours_id = u32::from(ours);
    if server_branch == ours_id && server_tip >= NU8_MAINNET_HEIGHT && ours == newest_known() {
        // The server says NU7 where NU8 is active: trust the height.
        BranchCheck::UpgradeAhead
    } else if server_branch == ours_id {
        BranchCheck::Match
    } else if server_branch == NU8_BRANCH_ID && ours == newest_known() {
        BranchCheck::UpgradeAhead
    } else {
        BranchCheck::Mismatch { server: server_branch, ours: ours_id }
    }
}

/// Applies a check to the in-memory flag; `Err` text when syncing must stop.
pub(crate) fn apply(check: &BranchCheck) -> Result<(), String> {
    match check {
        BranchCheck::Match => {
            set_upgrade_ahead(false);
            Ok(())
        }
        BranchCheck::UpgradeAhead => {
            set_upgrade_ahead(true);
            Ok(())
        }
        BranchCheck::Mismatch { server, ours } => Err(format!(
            "the server is on a different network upgrade (branch {server:08x}, Lock it expects {ours:08x}); syncing stopped to stay safe"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NU7: u32 = 0x7719_0AD9;
    const TIP: u32 = 3_680_000;

    #[test]
    fn branch_ids_are_read_as_servers_write_them() {
        assert_eq!(parse_branch("77190ad9"), Some(NU7));
        assert_eq!(parse_branch("0x42E13092"), Some(NU8_BRANCH_ID));
        assert_eq!(parse_branch(" 42e13092 "), Some(NU8_BRANCH_ID));
        assert_eq!(parse_branch(""), None);
        assert_eq!(parse_branch("nope"), None);
        assert_eq!(parse_branch("123456789"), None);
    }

    #[test]
    fn the_engine_knows_nu7_as_its_newest_upgrade() {
        assert_eq!(newest_known(), BranchId::Nu7);
        assert_eq!(u32::from(BranchId::Nu7), NU7);
    }

    #[test]
    fn matching_branches_sync_and_send_as_now() {
        assert_eq!(judge(NU7, TIP), BranchCheck::Match);
    }

    #[test]
    fn nu8_after_nu7_keeps_syncing_and_pauses_sending() {
        assert_eq!(judge(NU8_BRANCH_ID, TIP), BranchCheck::UpgradeAhead);
    }

    #[test]
    fn nu8_before_nu7_activation_is_a_mismatch() {
        // Before NU7 (3,543,405) this engine expects an older branch: NU8 makes no sense there.
        let before = 3_500_000;
        let ours = u32::from(BranchId::for_height(&MainNetwork, BlockHeight::from_u32(before)));
        assert_ne!(ours, NU7);
        assert_eq!(judge(NU8_BRANCH_ID, before), BranchCheck::Mismatch { server: NU8_BRANCH_ID, ours });
    }

    #[test]
    fn any_other_branch_stops_syncing() {
        assert!(matches!(judge(0xDEAD_BEEF, TIP), BranchCheck::Mismatch { .. }));
        assert!(matches!(judge(0xC8E7_1055, TIP), BranchCheck::Mismatch { .. }), "NU6 at a NU7 tip");
    }

    #[test]
    fn the_flag_is_set_and_cleared_in_memory() {
        apply(&BranchCheck::UpgradeAhead).unwrap();
        assert!(upgrade_ahead());
        apply(&BranchCheck::Match).unwrap();
        assert!(!upgrade_ahead());
        let stop = apply(&BranchCheck::Mismatch { server: 1, ours: NU7 }).unwrap_err();
        assert!(stop.contains("syncing stopped"), "{stop}");
        assert!(!upgrade_ahead(), "a mismatch does not set the flag");
    }

    #[test]
    fn from_nu8s_height_a_server_still_on_nu7_does_not_count() {
        assert_eq!(judge(NU7, NU8_MAINNET_HEIGHT - 1), BranchCheck::Match);
        assert_eq!(judge(NU7, NU8_MAINNET_HEIGHT), BranchCheck::UpgradeAhead);
        assert_eq!(judge(NU8_BRANCH_ID, NU8_MAINNET_HEIGHT + 10), BranchCheck::UpgradeAhead);
    }
}
