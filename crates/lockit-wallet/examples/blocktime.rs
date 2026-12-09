//! Times reading 1,000 compact blocks (3,659,000 to 3,659,999), wallet-side,
//! the same way Lock it reads them. One run per server, in order.
//!
//!     blocktime.exe HOST:PORT [HOST:PORT ...]
//!
//! - an onion server goes through Lock it's Tor gateway on 127.0.0.1:9152
//!   (Lock it must be running with that onion server chosen);
//! - 127.0.0.1:8137 is Go Max (plain);
//! - port 443 uses TLS, other ports on home addresses are plain.

use std::time::Instant;

use lockit_wallet::{set_onion_gateway, Server};
use zcash_client_backend::proto::service::{BlockId, BlockRange};

const FROM: u64 = 3_659_000;
const TO: u64 = 3_659_999;

fn server(text: &str) -> Option<Server> {
    let (host, port) = text.rsplit_once(':')?;
    let port: u16 = port.parse().ok()?;
    Some(if host == "127.0.0.1" && port == 8137 {
        Server::OwnNode { port }
    } else {
        Server::Custom { host: host.to_owned(), port }
    })
}

async fn time_one(server: &Server) -> Result<(u64, f64), String> {
    let mut client = server.connect().await.map_err(|e| e.to_string())?;
    let range = BlockRange {
        start: Some(BlockId { height: FROM, hash: vec![] }),
        end: Some(BlockId { height: TO, hash: vec![] }),
        ..Default::default()
    };
    let started = Instant::now();
    let mut stream = client.get_block_range(range).await.map_err(|e| e.message().to_owned())?.into_inner();
    let mut blocks = 0u64;
    while let Some(block) = stream.message().await.map_err(|e| e.message().to_owned())? {
        let _ = block.height;
        blocks += 1;
    }
    Ok((blocks, started.elapsed().as_secs_f64()))
}

fn main() {
    set_onion_gateway(9152);
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: blocktime HOST:PORT [HOST:PORT ...]");
        std::process::exit(2);
    }
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
    println!("1,000 compact blocks ({FROM} to {TO}), one run each:");
    for arg in args {
        let Some(server) = server(&arg) else {
            println!("{arg}: not HOST:PORT");
            continue;
        };
        let what = if server.is_onion() { "onion, via Tor gateway" } else if matches!(server, Server::OwnNode { .. }) { "Go Max" } else { "direct" };
        match runtime.block_on(time_one(&server)) {
            Ok((blocks, secs)) => println!("{} ({what}): {blocks} blocks in {secs:.2} s", server.label()),
            Err(e) => println!("{} ({what}): failed: {e}", server.label()),
        }
    }
}
