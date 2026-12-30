use std::collections::{HashMap, HashSet};

use alloy_primitives::TxHash;
use futures::StreamExt;

use application::{
    crossings::{self, CrossingLink, CrossingStatus, LinkSide, Side},
    eth::marks::{Marker, Markers},
};
use domain::eth::EthAddress;

use crate::state::AppState;

const MAX_TRANSACTIONS: usize = 32;
const CROSSINGS_OF_ONE: usize = 4;
const AT_ONCE: usize = 4;
const BRIDGE: &str = "bridge";

#[derive(Clone, Copy)]
pub struct Touch {
    pub tx: TxHash,
    pub from: EthAddress,
    pub to: EthAddress,
}

pub struct Passage {
    pub link: CrossingLink,
    pub from: Option<(u64, EthAddress)>,
    pub to: Option<(u64, EthAddress)>,
}

async fn candidates(touches: &[Touch], markers: &Markers) -> Vec<TxHash> {
    let addresses: Vec<EthAddress> = touches
        .iter()
        .flat_map(|touch| [touch.from, touch.to])
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let bridges: HashSet<EthAddress> = match markers.marks(&addresses).await {
        Ok(marks) => marks
            .into_iter()
            .filter(|(_, marks)| marks.iter().any(|mark| mark.category == BRIDGE))
            .map(|(address, _)| address)
            .collect(),
        Err(error) => {
            tracing::warn!("could not tell which addresses are bridges: {error}");
            return Vec::new();
        }
    };
    let mut seen = HashSet::new();
    touches
        .iter()
        .filter(|touch| bridges.contains(&touch.from) || bridges.contains(&touch.to))
        .map(|touch| touch.tx)
        .filter(|tx| seen.insert(*tx))
        .take(MAX_TRANSACTIONS)
        .collect()
}

pub async fn find(
    state: &AppState,
    chain_id: u64,
    dataset: bool,
    touches: &[Touch],
    markers: &Markers,
) -> Vec<Passage> {
    let Some(chain) = state.chain(Some(&chain_id.to_string())) else {
        return Vec::new();
    };
    let resolver = state.crossing_resolver(dataset);
    let rpc = chain.rpc_source().clone();
    let found: HashMap<TxHash, Vec<Passage>> =
        futures::stream::iter(candidates(touches, markers).await)
            .map(|hash| {
                let resolver = resolver.clone();
                let rpc = rpc.clone();
                async move {
                    let mined = match rpc.mined(&hash).await {
                        Ok(Some(mined)) => mined,
                        Ok(None) => return (hash, Vec::new()),
                        Err(error) => {
                            tracing::warn!("chain {chain_id}: no receipt of {hash}: {error}");
                            return (hash, Vec::new());
                        }
                    };
                    let at = mined.tx().timestamp();
                    let mut passages = Vec::new();
                    for crossing in crossings::read(chain_id, &mined)
                        .into_iter()
                        .take(CROSSINGS_OF_ONE)
                    {
                        let answer = resolver.other_side(chain_id, &crossing, at).await;
                        let mut from = None;
                        let mut to = None;
                        match crossing.side {
                            Side::Departure => from = Some((chain_id, *mined.tx().from())),
                            Side::Arrival => {
                                to = crossing.party.map(|party| (chain_id, party));
                            }
                        }
                        let far = answer.side.map(|far| {
                            match crossing.side {
                                Side::Departure => {
                                    to = far.crossing.party.map(|party| (far.chain, party));
                                }
                                Side::Arrival => {
                                    from = Some((far.chain, *far.mined.tx().from()));
                                }
                            }
                            LinkSide::new(
                                far.chain,
                                *far.mined.tx().tx_hash(),
                                far.mined.tx().timestamp(),
                                &far.crossing,
                            )
                        });
                        let status: CrossingStatus = answer.status;
                        passages.push(Passage {
                            link: CrossingLink::new(
                                &crossing,
                                LinkSide::new(chain_id, hash, at, &crossing),
                                status,
                                far,
                            ),
                            from,
                            to,
                        });
                    }
                    (hash, passages)
                }
            })
            .buffer_unordered(AT_ONCE)
            .collect()
            .await;
    let mut ordered: Vec<(TxHash, Vec<Passage>)> = found.into_iter().collect();
    ordered.sort_by_key(|(hash, _)| *hash);
    ordered
        .into_iter()
        .flat_map(|(_, passages)| passages)
        .collect()
}
