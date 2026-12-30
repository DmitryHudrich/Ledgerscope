use std::{
    collections::HashMap,
    io,
    sync::{Arc, LazyLock},
    time::Duration,
};

use alloy_primitives::{B256, TxHash, U256};
use futures::StreamExt;
use serde::{Deserialize, Serialize};

use domain::{
    chain::{self, AssetKind, Bucket, ChainAddress, ChainFamily, CrossingId},
    eth::{BlockRange, EthAddress, EthLog, MinedTx, SourceKind, TagSource},
    registry::Risk,
};

use crate::{
    eth::{marks::Mark, ports::EthRpcSource},
    taint::{Asset, Move, MoveKind, SYNTHETIC_SLOT, TxFlow},
};

mod history;
mod memory;
mod protocols;

pub use history::PeerHistory;
pub use memory::{CrossingKey, CrossingMemory, CrossingStore};
pub use protocols::read;

const RECEIPTS_AT_ONCE: usize = 4;
const CLOCK_SLACK_SECS: u64 = 120;
const NEAR_BLOCKS: u64 = 1_000;
const CLOSE_BLOCKS: u64 = 16;
const HEAD_SLACK: u64 = 3;
const MAX_ROUNDS: u32 = 48;
const HUNG_TIMES: usize = 4;
const QUICK_ANSWER: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Side {
    Departure,
    Arrival,
}

impl Side {
    pub fn as_str(self) -> &'static str {
        match self {
            Side::Departure => "departure",
            Side::Arrival => "arrival",
        }
    }

    pub fn other(self) -> Self {
        match self {
            Side::Departure => Side::Arrival,
            Side::Arrival => Side::Departure,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Network {
    pub number: String,
    pub name: String,
    pub chain: Option<u64>,
}

impl Network {
    fn unlisted(number: &str) -> Self {
        Self {
            number: number.to_owned(),
            name: format!("network {number}"),
            chain: None,
        }
    }

    fn show(&self, raw: &B256) -> String {
        let short = raw[..12].iter().all(|byte| *byte == 0);
        if self.name.starts_with("Solana") {
            return bs58::encode(raw).into_string();
        }
        if !short {
            return raw.to_string();
        }
        let address = EthAddress::from_word(*raw);
        match self.chain {
            Some(id) => ChainAddress::of_eth(id, &address).to_string(),
            None => address.to_string(),
        }
    }
}

#[derive(Deserialize)]
struct Listing {
    protocol: String,
    source: String,
    networks: Vec<(String, String, Option<u64>)>,
}

static LISTINGS: LazyLock<Vec<Listing>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("crossings/networks.json")).unwrap_or_else(|error| {
        tracing::error!("the bridge network list is unreadable: {error}");
        Vec::new()
    })
});

pub fn network(protocol: &str, number: &str) -> Network {
    LISTINGS
        .iter()
        .filter(|listing| listing.protocol == protocol)
        .flat_map(|listing| &listing.networks)
        .find(|(known, _, _)| known == number)
        .map_or_else(
            || Network::unlisted(number),
            |(number, name, chain)| Network {
                number: number.clone(),
                name: name.clone(),
                chain: *chain,
            },
        )
}

pub fn network_sources(protocol: &str) -> impl Iterator<Item = &'static str> {
    LISTINGS
        .iter()
        .filter(move |listing| listing.protocol == protocol)
        .map(|listing| listing.source.as_str())
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Crossing {
    pub protocol: &'static str,
    pub id: B256,
    pub side: Side,
    pub contract: EthAddress,
    pub vault: Option<EthAddress>,
    pub network: Option<Network>,
    pub party: Option<EthAddress>,
    pub recipient: Option<String>,
    pub token: Option<EthAddress>,
    pub sent: Option<U256>,
    pub amount: Option<U256>,
    pub far_contract: Option<EthAddress>,
    pub nonce: Option<B256>,
}

impl Crossing {
    fn new(protocol: &'static str, id: B256, side: Side, contract: EthAddress) -> Self {
        Self {
            protocol,
            id,
            side,
            contract,
            vault: None,
            network: None,
            party: None,
            recipient: None,
            token: None,
            sent: None,
            amount: None,
            far_contract: None,
            nonce: None,
        }
    }

    pub fn order(&self) -> CrossingId {
        CrossingId {
            protocol: self.protocol,
            id: self.id.0,
        }
    }

    pub fn bucket(&self) -> Bucket {
        Bucket::Bridge(self.order())
    }

    pub fn thread(&self, flow: &mut TxFlow) -> bool {
        match self.side {
            Side::Departure => self.thread_departure(flow),
            Side::Arrival => self.thread_arrival(flow),
        }
    }

    fn thread_departure(&self, flow: &mut TxFlow) -> bool {
        let Some(sent) = self.sent.filter(|sent| !sent.is_zero()) else {
            return false;
        };
        let into = |bucket: &Bucket| {
            bucket.is_nowhere()
                || bucket
                    .eth()
                    .is_some_and(|address| address == self.contract || Some(address) == self.vault)
        };
        let fitting: Vec<usize> = flow
            .moves
            .iter()
            .enumerate()
            .filter(|(_, moved)| into(&moved.to) && moved.amount >= sent)
            .map(|(index, _)| index)
            .collect();
        let exact: Vec<usize> = fitting
            .iter()
            .copied()
            .filter(|index| flow.moves[*index].amount == sent)
            .collect();
        let chosen = if exact.is_empty() { fitting } else { exact };
        let Some(index) = self
            .only(flow, chosen)
            .or_else(|| self.paid_with_the_call(flow, sent))
        else {
            return false;
        };
        let whole = flow.moves[index].clone();
        flow.moves[index].to = self.bucket();
        flow.moves[index].amount = sent;
        if whole.amount > sent {
            let mut rest = whole;
            rest.amount = rest.amount.saturating_sub(sent);
            flow.moves.insert(index + 1, rest);
        }
        true
    }

    fn thread_arrival(&self, flow: &mut TxFlow) -> bool {
        let (Some(party), Some(amount)) = (self.party, self.amount) else {
            return false;
        };
        let fitting: Vec<usize> = flow
            .moves
            .iter()
            .enumerate()
            .filter(|(_, moved)| {
                moved.amount == amount
                    && moved.to.eth() == Some(party)
                    && moved.from != moved.to
                    && !moved.from.is_bridge()
            })
            .map(|(index, _)| index)
            .collect();
        let silent = fitting.is_empty() && self.token == Some(EthAddress::ZERO);
        if silent {
            let chain = flow.meta.tx.chain();
            flow.moves.push(Move {
                slot: SYNTHETIC_SLOT,
                kind: MoveKind::Transfer,
                asset: Asset::native(chain),
                from: self.bucket(),
                to: Bucket::of_eth(chain, &party),
                amount,
            });
            return true;
        }
        let handed =
            |moved: &Move| moved.amount == amount && moved.from.eth() == Some(self.contract);
        let fitting = if fitting.is_empty() {
            flow.moves
                .iter()
                .enumerate()
                .filter(|(_, moved)| handed(moved))
                .map(|(index, _)| index)
                .collect()
        } else {
            fitting
        };
        let Some(index) = self.only(flow, fitting) else {
            return false;
        };
        flow.moves[index].from = self.bucket();
        true
    }

    fn paid_with_the_call(&self, flow: &TxFlow, sent: U256) -> Option<usize> {
        if self.token != Some(EthAddress::ZERO) {
            return None;
        }
        let mut native = flow
            .moves
            .iter()
            .enumerate()
            .filter(|(_, moved)| moved.asset.kind == AssetKind::Native);
        let (index, moved) = native.next()?;
        (native.next().is_none() && flow.senders.contains(&moved.from) && moved.amount >= sent)
            .then_some(index)
    }

    fn only(&self, flow: &TxFlow, found: Vec<usize>) -> Option<usize> {
        if let [index] = found[..] {
            return Some(index);
        }
        let token = self.token?;
        let named: Vec<usize> = found
            .into_iter()
            .filter(|index| match &flow.moves[*index].asset.kind {
                AssetKind::Native => token == EthAddress::ZERO,
                AssetKind::Token(known) => known.eth() == Some(token),
                AssetKind::Issued(_) => false,
            })
            .collect();
        match named[..] {
            [index] => Some(index),
            _ => None,
        }
    }
}

pub fn title(protocol: &str) -> &'static str {
    protocols::title(protocol)
}

pub fn mark_of(order: &CrossingId) -> Mark {
    Mark {
        category: "bridge".to_owned(),
        name: title(order.protocol).to_owned(),
        risk: Risk::Low,
        confidence: 1.0,
        source: TagSource::new(SourceKind::Heuristic, "bridge_order", 1),
        note: format!("order 0x{}", alloy_primitives::hex::encode(order.id)),
        since: None,
        until: None,
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Hunt {
    pub side: Side,
    pub contracts: Vec<EthAddress>,
    pub events: Vec<B256>,
    pub topics: [Option<B256>; 3],
    pub word: Option<(usize, B256)>,
    pub from: u64,
    pub to: u64,
}

impl Hunt {
    pub fn fits(&self, log: &EthLog) -> bool {
        let Some((event, topics)) = log.topics().split_first() else {
            return false;
        };
        self.contracts.contains(log.address())
            && self.events.contains(event)
            && self
                .topics
                .iter()
                .enumerate()
                .all(|(index, wanted)| wanted.is_none() || topics.get(index) == wanted.as_ref())
            && self.word.is_none_or(|(index, wanted)| {
                let start = index * 32;
                log.data().get(start..start + 32) == Some(wanted.as_slice())
            })
    }
}

async fn time_of(rpc: &dyn EthRpcSource, block: u64) -> Result<u64, io::Error> {
    for _ in 0..HUNG_TIMES {
        if let Ok(answer) = tokio::time::timeout(QUICK_ANSWER, rpc.block_time(block)).await {
            return answer?.ok_or_else(|| io::Error::other("the node named no block time"));
        }
    }
    Err(io::Error::other("the nodes did not tell a block time"))
}

fn between(low: (u64, u64), high: (u64, u64), at: u64) -> u64 {
    let blocks = u128::from(high.0 - low.0);
    let seconds = u128::from(high.1.saturating_sub(low.1).max(1));
    let passed = u128::from(at.saturating_sub(low.1));
    let step = u64::try_from(blocks * passed / seconds).unwrap_or(u64::MAX);
    low.0.saturating_add(step).clamp(low.0 + 1, high.0 - 1)
}

pub async fn blocks_around(
    rpc: &dyn EthRpcSource,
    at: u64,
    head: (u64, u64),
) -> Result<(u64, u64), io::Error> {
    if at >= head.1 {
        return Ok((head.0, head.0));
    }
    let mut high = head;
    let mut low = head;
    let mut back = NEAR_BLOCKS;
    while low.1 > at && low.0 > 1 {
        high = low;
        let block = low.0.saturating_sub(back).max(1);
        low = (block, time_of(rpc, block).await?);
        let pace = (high.0 - low.0) / high.1.saturating_sub(low.1).max(1) + 1;
        let left = low.1.saturating_sub(at);
        let spacing = high.1.saturating_sub(low.1) / (high.0 - low.0).max(1);
        back = left
            .checked_div(spacing)
            .unwrap_or_else(|| left.saturating_mul(pace))
            .saturating_add(NEAR_BLOCKS);
    }
    for round in 0..MAX_ROUNDS {
        if high.0 - low.0 <= CLOSE_BLOCKS || low.1 >= at {
            break;
        }
        let block = if round % 3 == 2 {
            low.0 + (high.0 - low.0) / 2
        } else {
            between(low, high, at)
        };
        let time = time_of(rpc, block).await?;
        if time <= at {
            low = (block, time);
        } else {
            high = (block, time);
        }
    }
    Ok((low.0, high.0))
}

pub async fn head_time(rpc: &dyn EthRpcSource) -> Result<(u64, u64), io::Error> {
    let head = rpc.head_block().await?.saturating_sub(HEAD_SLACK).max(1);
    Ok((head, time_of(rpc, head).await?))
}

pub async fn blocks_between(
    rpc: &dyn EthRpcSource,
    from: u64,
    to: u64,
) -> Result<BlockRange, io::Error> {
    let head = head_time(rpc).await?;
    let (first, last) =
        futures::future::try_join(blocks_around(rpc, from, head), blocks_around(rpc, to, head))
            .await?;
    Ok(BlockRange::new(first.0, last.1))
}

#[async_trait::async_trait]
pub trait CrossingFinder: Send + Sync {
    async fn candidates(&self, hunt: &Hunt) -> Result<Vec<TxHash>, io::Error>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CrossingStatus {
    Linked,
    NotFound,
    ChainNotServed,
    Unsearchable,
    NotFollowed,
    LimitReached,
    Failed,
}

impl CrossingStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            CrossingStatus::Linked => "linked",
            CrossingStatus::NotFound => "not_found",
            CrossingStatus::ChainNotServed => "chain_not_served",
            CrossingStatus::Unsearchable => "unsearchable",
            CrossingStatus::NotFollowed => "not_followed",
            CrossingStatus::LimitReached => "limit_reached",
            CrossingStatus::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LinkSide {
    pub chain: u64,
    pub tx: TxHash,
    pub time: u64,
    pub contract: EthAddress,
    pub party: Option<EthAddress>,
    pub token: Option<EthAddress>,
    pub amount: Option<U256>,
}

impl LinkSide {
    pub fn new(chain: u64, tx: TxHash, time: u64, crossing: &Crossing) -> Self {
        Self {
            chain,
            tx,
            time,
            contract: crossing.contract,
            party: crossing.party,
            token: crossing.token,
            amount: match crossing.side {
                Side::Departure => crossing.sent.or(crossing.amount),
                Side::Arrival => crossing.amount,
            },
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CrossingLink {
    pub order: CrossingId,
    pub side: Side,
    pub network: Option<Network>,
    pub recipient: Option<String>,
    pub near: LinkSide,
    pub status: CrossingStatus,
    pub far: Option<LinkSide>,
}

impl CrossingLink {
    pub fn new(
        crossing: &Crossing,
        near: LinkSide,
        status: CrossingStatus,
        far: Option<LinkSide>,
    ) -> Self {
        Self {
            order: crossing.order(),
            side: crossing.side,
            network: crossing.network.clone(),
            recipient: crossing.recipient.clone(),
            near,
            status,
            far,
        }
    }
}

#[derive(Clone)]
pub struct Reach {
    pub finders: Vec<Arc<dyn CrossingFinder>>,
    pub rpc: Arc<dyn EthRpcSource>,
}

#[derive(Clone, Default)]
pub struct CrossingResolver {
    chains: HashMap<u64, Reach>,
    memory: Arc<CrossingMemory>,
}

pub struct FarSide {
    pub chain: u64,
    pub mined: MinedTx,
    pub crossing: Crossing,
}

pub struct Answer {
    pub status: CrossingStatus,
    pub side: Option<FarSide>,
}

impl Answer {
    fn without(status: CrossingStatus) -> Self {
        Self { status, side: None }
    }
}

impl CrossingResolver {
    pub fn new(chains: HashMap<u64, Reach>, memory: Arc<CrossingMemory>) -> Self {
        Self { chains, memory }
    }

    pub async fn other_side(&self, chain: u64, crossing: &Crossing, at: u64) -> Answer {
        let peers: Vec<u64> = match &crossing.network {
            Some(network) => network.chain.into_iter().collect(),
            None => {
                let mut all: Vec<u64> = self.chains.keys().copied().collect();
                all.retain(|id| *id != chain);
                all.sort_unstable();
                all
            }
        };
        let mut status = CrossingStatus::ChainNotServed;
        for peer in peers {
            let Some(reach) = self.chains.get(&peer) else {
                continue;
            };
            let answer = self.seek(reach, chain, peer, crossing, at).await;
            if answer.side.is_some() {
                return answer;
            }
            status = answer.status;
        }
        Answer::without(status)
    }

    async fn seek(
        &self,
        reach: &Reach,
        near: u64,
        far: u64,
        crossing: &Crossing,
        at: u64,
    ) -> Answer {
        let Some(hunt) = protocols::hunt(crossing, near, far, at) else {
            return Answer::without(CrossingStatus::Unsearchable);
        };
        let key = CrossingKey {
            order: crossing.order(),
            side: hunt.side,
            chain: far,
        };
        if let Some(tx) = self.memory.linked(&key).await
            && let Ok(Some(side)) = confirm(reach, near, far, crossing, &hunt, vec![tx]).await
        {
            return Answer {
                status: CrossingStatus::Linked,
                side: Some(side),
            };
        }
        let finders = reach.finders.len();
        if self.memory.missed(key, finders) {
            return Answer::without(CrossingStatus::NotFound);
        }
        let mut failed = false;
        for finder in &reach.finders {
            match finder.candidates(&hunt).await {
                Ok(candidates) => {
                    match confirm(reach, near, far, crossing, &hunt, candidates).await {
                        Ok(Some(side)) => {
                            let tx = side.mined.tx();
                            self.memory.link(key, *tx.tx_hash(), tx.timestamp()).await;
                            return Answer {
                                status: CrossingStatus::Linked,
                                side: Some(side),
                            };
                        }
                        Ok(None) => {}
                        Err(error) => {
                            tracing::warn!("chain {far}: no transaction of a crossing: {error}");
                            failed = true;
                        }
                    }
                }
                Err(error) => {
                    tracing::warn!("chain {far}: could not look for a bridge crossing: {error}");
                    failed = true;
                }
            }
        }
        if failed {
            return Answer::without(CrossingStatus::Failed);
        }
        self.memory.miss(key, finders, &hunt);
        Answer::without(CrossingStatus::NotFound)
    }
}

async fn confirm(
    reach: &Reach,
    near: u64,
    far: u64,
    crossing: &Crossing,
    hunt: &Hunt,
    candidates: Vec<TxHash>,
) -> Result<Option<FarSide>, io::Error> {
    let rpc = reach.rpc.as_ref();
    let mut mined = futures::stream::iter(candidates)
        .map(|hash| async move { rpc.mined(&hash).await })
        .buffered(RECEIPTS_AT_ONCE);
    let mut failure = None;
    while let Some(answer) = mined.next().await {
        let mined = match answer {
            Ok(Some(mined)) => mined,
            Ok(None) => continue,
            Err(error) => {
                failure = Some(error);
                continue;
            }
        };
        let found = read(far, &mined).into_iter().find(|found| {
            found.order() == crossing.order()
                && found.side == hunt.side
                && found
                    .network
                    .as_ref()
                    .is_none_or(|network| network.chain == Some(near))
        });
        if let Some(crossing) = found {
            return Ok(Some(FarSide {
                chain: far,
                mined,
                crossing,
            }));
        }
    }
    failure.map_or(Ok(None), Err)
}

fn window(side: Side, at: u64, longest: u64) -> (u64, u64) {
    match side {
        Side::Arrival => (
            at.saturating_sub(CLOCK_SLACK_SECS),
            at.saturating_add(longest),
        ),
        Side::Departure => (
            at.saturating_sub(longest),
            at.saturating_add(CLOCK_SLACK_SECS),
        ),
    }
}

fn evm(chain: u64) -> bool {
    ChainFamily::of(chain) == ChainFamily::Evm
}

fn traced(chain: u64) -> bool {
    chain::profile(chain).is_some_and(|profile| profile.traced)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use alloy_primitives::Bytes;
    use domain::eth::{BlockRef, EthReceipt};

    use super::*;

    struct Clock {
        asked: AtomicUsize,
    }

    const HEAD: u64 = 25_000_000;

    fn time(block: u64) -> u64 {
        if block < 15_000_000 {
            block * 13
        } else {
            15_000_000 * 13 + (block - 15_000_000) * 12
        }
    }

    #[async_trait::async_trait]
    impl EthRpcSource for Clock {
        async fn head_block(&self) -> Result<u64, io::Error> {
            Ok(HEAD)
        }

        async fn call(&self, _: &EthAddress, _: &[u8], _: BlockRef) -> Result<Bytes, io::Error> {
            Ok(Bytes::new())
        }

        async fn code(&self, _: &EthAddress, _: BlockRef) -> Result<Bytes, io::Error> {
            Ok(Bytes::new())
        }

        async fn receipt(&self, _: &TxHash) -> Result<Option<EthReceipt>, io::Error> {
            Ok(None)
        }

        async fn block_time(&self, block: u64) -> Result<Option<u64>, io::Error> {
            self.asked.fetch_add(1, Ordering::Relaxed);
            Ok(Some(time(block)))
        }
    }

    #[tokio::test]
    async fn blocks_of_a_moment_are_found_in_a_few_questions() {
        for wanted in [2, 40_000, 14_999_999, 15_000_001, 24_990_000, HEAD - 5] {
            let clock = Clock {
                asked: AtomicUsize::new(0),
            };
            let head = head_time(&clock).await.unwrap();
            let (low, high) = blocks_around(&clock, time(wanted), head).await.unwrap();
            assert!(low <= wanted && wanted <= high, "{low} {wanted} {high}");
            assert!(high - low <= CLOSE_BLOCKS || time(low) == time(wanted) || low == wanted);
            assert!(clock.asked.load(Ordering::Relaxed) <= 24);
        }
    }

    #[test]
    fn every_network_of_the_list_is_read() {
        assert!(LISTINGS.iter().all(|listing| {
            !listing.networks.is_empty() && listing.source.starts_with("https://")
        }));
        assert_eq!(network("layerzero_oft", "30420").chain, Some(728_126_428));
        assert_eq!(network("debridge_dln", "7565164").chain, None);
        assert!(network("debridge_dln", "7565164").name.contains("Solana"));
        assert_eq!(network("across", "77777").name, "network 77777");
        assert_eq!(network_sources("across").count(), 2);
    }
}
