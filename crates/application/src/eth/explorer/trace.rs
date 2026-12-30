use std::{
    collections::{HashMap, HashSet},
    io,
    sync::Arc,
    time::Instant,
};

use alloy_primitives::{TxHash, U256};
use futures::StreamExt;

use domain::{
    chain::{AssetKind, Bucket, TxRef},
    eth::{
        EthAddress, Interaction, InteractionEdge, InteractionId, InteractionKind, MinedTx, TxMeta,
        graph::NativeTransfer,
    },
    registry::Risk,
};

use super::{
    ASKING_CHUNK, AddressGraph, CANCELLED, Drawn, EthExplorer, Exploration, ExploreError,
    ExploreRequest, Ready, Walked,
};
use crate::eth::ports::HistorySpan;
use crate::{
    crossings::{self, Crossing, CrossingLink, CrossingStatus, LinkSide, Side},
    eth::{
        build::{BuildRun, BuildStage},
        exposure::{self, Exposure},
        flows,
        marks::{BucketMarks, Marker},
        ports::AddressHistory,
    },
    taint::{
        self, Asset, Backtrace, Direction, Openings, SYNTHETIC_SLOT, TaintMethod, TaintPolicy,
        TaintScope, TaintTrace, TaintedMove, TxFlow, Upstream,
    },
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TraceDirection {
    #[default]
    Forward,
    Backward,
    Both,
}

impl TraceDirection {
    pub fn as_str(self) -> &'static str {
        match self {
            TraceDirection::Forward => "forward",
            TraceDirection::Backward => "backward",
            TraceDirection::Both => "both",
        }
    }

    fn forward(self) -> bool {
        matches!(self, TraceDirection::Forward | TraceDirection::Both)
    }

    fn backward(self) -> bool {
        matches!(self, TraceDirection::Backward | TraceDirection::Both)
    }
}

pub const DEFAULT_MAX_ORIGINS: usize = 48;
pub const MAX_ORIGINS: usize = 256;
const MAX_OPENINGS: usize = 256;
const OPENING_CONCURRENCY: usize = 8;
const MAX_CROSSINGS: usize = 32;
const CROSSINGS_AT_ONCE: usize = 4;
const HISTORIES_AT_ONCE: usize = 4;
const HISTORY_TXS: usize = 150;
const CLOCK_SLACK_SECS: u64 = 120;

#[derive(Clone, Debug)]
pub struct TraceRequest {
    pub policy: TaintPolicy,
    pub stops: Vec<EthAddress>,
    pub wrapped_native: Option<EthAddress>,
    pub direction: TraceDirection,
    pub max_origins: usize,
    pub compare: bool,
}

impl Default for TraceRequest {
    fn default() -> Self {
        Self {
            policy: TaintPolicy::default(),
            stops: Vec::new(),
            wrapped_native: None,
            direction: TraceDirection::Forward,
            max_origins: DEFAULT_MAX_ORIGINS,
            compare: false,
        }
    }
}

#[derive(Clone)]
pub struct PeerChain {
    pub explorer: Arc<EthExplorer>,
    pub marker: Arc<dyn Marker>,
    pub wrapped_native: Option<EthAddress>,
    pub history: Option<Arc<dyn AddressHistory>>,
}

pub struct Across {
    pub peers: HashMap<u64, PeerChain>,
    pub resolver: crossings::CrossingResolver,
    pub reach_secs: u64,
}

#[derive(Debug)]
pub struct ChainGraph {
    pub chain: u64,
    pub graph: AddressGraph,
}

#[derive(Debug)]
pub struct TaintGraph {
    near: ChainGraph,
    peers: Vec<ChainGraph>,
    links: Vec<CrossingLink>,
    direction: TraceDirection,
    forward: Option<TaintTrace>,
    backward: Option<Backtrace>,
    seeds: Vec<Bucket>,
    sinks: Vec<Bucket>,
    marks: BucketMarks,
    exposures: Vec<Exposure>,
    compared: Vec<Exposure>,
    unopened: Vec<(Bucket, Asset)>,
    gapped: bool,
}

impl TaintGraph {
    pub fn marks(&self) -> &BucketMarks {
        &self.marks
    }

    pub fn exposures(&self) -> &[Exposure] {
        &self.exposures
    }

    pub fn compared(&self) -> &[Exposure] {
        &self.compared
    }

    pub fn unopened(&self) -> &[(Bucket, Asset)] {
        &self.unopened
    }

    pub fn gapped(&self) -> bool {
        self.gapped
    }

    pub fn near(&self) -> &ChainGraph {
        &self.near
    }

    pub fn peers(&self) -> &[ChainGraph] {
        &self.peers
    }

    pub fn chains(&self) -> impl Iterator<Item = &ChainGraph> {
        std::iter::once(&self.near).chain(&self.peers)
    }

    pub fn links(&self) -> &[CrossingLink] {
        &self.links
    }

    pub fn direction(&self) -> TraceDirection {
        self.direction
    }

    pub fn forward(&self) -> Option<&TaintTrace> {
        self.forward.as_ref()
    }

    pub fn backward(&self) -> Option<&Backtrace> {
        self.backward.as_ref()
    }

    pub fn seeds(&self) -> &[Bucket] {
        &self.seeds
    }

    pub fn sinks(&self) -> &[Bucket] {
        &self.sinks
    }
}

struct Known {
    mined: MinedTx,
    interactions: Vec<Interaction>,
    flow: Option<TxFlow>,
    crossings: Vec<Crossing>,
}

struct Leg<'a> {
    chain: u64,
    explorer: &'a EthExplorer,
    marker: &'a dyn Marker,
    wrapped_native: Option<EthAddress>,
    history: Option<&'a dyn AddressHistory>,
    oldest_first: bool,
    window: Option<(u64, u64)>,
    known: HashMap<TxHash, Known>,
    fetched: HashSet<EthAddress>,
    truncated: bool,
}

#[derive(Default)]
struct Gathered {
    depth: HashMap<Bucket, u32>,
    sinks: HashSet<Bucket>,
    marks: BucketMarks,
    openings: Arc<Openings>,
    asked: HashSet<(Bucket, Asset)>,
    links: Vec<CrossingLink>,
    crossed: HashSet<Bucket>,
}

struct Spread<T> {
    traced: T,
    scope: Scope,
}

struct Scope {
    tracked: Arc<HashSet<Bucket>>,
    sinks: Arc<HashSet<Bucket>>,
}

struct Walk<'a> {
    request: &'a ExploreRequest,
    taint: &'a TraceRequest,
    run: &'a BuildRun<'a>,
    across: Option<&'a Across>,
    seeds: &'a HashSet<Bucket>,
    hops: u32,
    max_nodes: usize,
}

struct Journey<'a> {
    walk: Walk<'a>,
    legs: Vec<Leg<'a>>,
    gathered: Gathered,
}

impl EthExplorer {
    pub async fn trace(
        &self,
        request: ExploreRequest,
        taint: TraceRequest,
        marker: &dyn Marker,
        across: Option<&Across>,
    ) -> Result<Exploration<TaintGraph>, ExploreError> {
        if request.roots().is_empty() {
            return Err(ExploreError::NoRoots);
        }
        self.weigh(&request)?;
        let run = BuildRun::begin(self.builds.as_ref(), request.spans());
        let stop = run.stop_signal();
        let traced = tokio::select! {
            traced = self.follow(&request, &taint, &run, marker, across) => traced,
            () = stop.notified() => Err(ExploreError::Io(io::Error::other(CANCELLED))),
        };
        run.finish(traced.as_ref().err().map(ToString::to_string));
        traced
    }

    async fn follow(
        &self,
        request: &ExploreRequest,
        taint: &TraceRequest,
        run: &BuildRun<'_>,
        marker: &dyn Marker,
        across: Option<&Across>,
    ) -> Result<Exploration<TaintGraph>, ExploreError> {
        let missing = match self.prepare(request, run).await? {
            Ready::Confirm(plan) => return Ok(Exploration::RpcNeeded(plan)),
            Ready::Walk(missing) => missing,
        };

        let hops = request
            .roots()
            .iter()
            .map(|root| root.depth())
            .max()
            .unwrap_or_default();
        let place = |address: &EthAddress| Bucket::of_eth(self.chain, address);
        let seeds: HashSet<Bucket> = request
            .roots()
            .iter()
            .map(|root| place(root.address()))
            .collect();
        run.stage(BuildStage::Walk, 0);
        let mut journey = Journey {
            walk: Walk {
                request,
                taint,
                run,
                across,
                seeds: &seeds,
                hops,
                max_nodes: self.limits.max_nodes,
            },
            legs: vec![Leg {
                chain: self.chain,
                explorer: self,
                marker,
                wrapped_native: taint.wrapped_native,
                history: None,
                window: None,
                oldest_first: false,
                known: HashMap::new(),
                fetched: HashSet::new(),
                truncated: false,
            }],
            gathered: Gathered {
                depth: seeds.iter().map(|address| (*address, 0)).collect(),
                sinks: taint.stops.iter().map(place).collect(),
                ..Gathered::default()
            },
        };

        let forward = if taint.direction.forward() {
            Some(journey.spread_forward().await?)
        } else {
            None
        };
        let backward = if taint.direction.backward() {
            Some(journey.spread_backward().await?)
        } else {
            None
        };
        let naming = Instant::now();
        journey.name_ends(&forward, &backward).await?;
        let named = naming.elapsed();

        let exposures = measure(
            &seeds,
            &journey.gathered.marks,
            taint.policy.method,
            forward.as_ref().map(|spread| &spread.traced),
            backward.as_ref().map(|spread| &spread.traced),
        );
        let compared = if taint.compare {
            journey.compare(&forward, &backward).await?
        } else {
            Vec::new()
        };
        let unopened = unopened(&journey.gathered, &forward, &backward);
        let forward = forward.map(|spread| spread.traced);
        let backward = backward.map(|spread| spread.traced);

        let traces: Vec<&TaintTrace> = forward
            .iter()
            .chain(backward.iter().map(Backtrace::trace))
            .collect();
        let drawing = Instant::now();
        let mut drawn = Vec::with_capacity(journey.legs.len());
        for leg in &journey.legs {
            drawn.push(ChainGraph {
                chain: leg.chain,
                graph: leg
                    .graph(&traces, &journey.gathered.depth, hops, run)
                    .await?,
            });
        }
        tracing::debug!(
            "the ends of the trace were named in {} ms, {} graphs drawn in {} ms",
            named.as_millis(),
            drawn.len(),
            drawing.elapsed().as_millis()
        );
        let mut drawn = drawn.into_iter();
        let Some(mut near) = drawn.next() else {
            return Err(ExploreError::NoRoots);
        };
        near.graph.filled = missing;
        let peers = drawn.collect();

        let mut seeds: Vec<Bucket> = seeds.iter().copied().collect();
        seeds.sort();
        let Gathered {
            sinks,
            marks,
            links,
            ..
        } = journey.gathered;
        let mut sinks: Vec<Bucket> = sinks.into_iter().collect();
        sinks.sort();

        Ok(Exploration::Graph(Box::new(TaintGraph {
            near,
            peers,
            links,
            direction: taint.direction,
            forward,
            backward,
            seeds,
            sinks,
            marks,
            exposures,
            compared,
            unopened,
            gapped: gapped(request),
        })))
    }
}

impl<'a> Leg<'a> {
    async fn touching(
        &self,
        request: &ExploreRequest,
        chunk: &[EthAddress],
    ) -> Result<(Vec<MinedTx>, bool), io::Error> {
        let Some((from, to)) = self.window else {
            return self
                .explorer
                .touching(chunk, request.spans(), self.explorer.limits.max_edges)
                .await;
        };
        let Some(history) = self.history else {
            return Ok((Vec::new(), true));
        };
        let span = HistorySpan {
            from_time: from,
            to_time: to,
            oldest_first: self.oldest_first,
        };
        let mut pages = futures::stream::iter(chunk.to_vec())
            .map(|address| async move { history.txs(&address, span, HISTORY_TXS).await })
            .buffered(HISTORIES_AT_ONCE);
        let mut found = Vec::new();
        let mut cut = false;
        while let Some(page) = pages.next().await {
            match page {
                Ok(page) => {
                    cut |= !page.complete;
                    found.extend(page.txs);
                }
                Err(error) => {
                    tracing::warn!("chain {}: no history of an address: {error}", self.chain);
                    cut = true;
                }
            }
        }
        Ok((found, cut))
    }

    async fn gather(
        &mut self,
        walk: &Walk<'_>,
        mut asking: Vec<EthAddress>,
    ) -> Result<(), ExploreError> {
        asking.retain(|address| !self.fetched.contains(address));
        asking.sort();
        asking.dedup();
        self.fetched.extend(asking.iter().copied());
        walk.run.grow(asking.len() as u64);

        for chunk in asking.chunks(ASKING_CHUNK) {
            let room = self
                .explorer
                .limits
                .max_edges
                .saturating_sub(self.known.len());
            let began = Instant::now();
            let (touched, cut) = self
                .touching(walk.request, chunk)
                .await
                .map_err(ExploreError::Io)?;
            let listed = began.elapsed();
            let found = touched.len();
            self.truncated |= cut;

            let mut fresh: HashMap<TxHash, MinedTx> = HashMap::new();
            for mined in touched {
                let hash = *mined.tx().tx_hash();
                if !self.known.contains_key(&hash) {
                    fresh.insert(hash, mined);
                }
            }

            if fresh.len() > room {
                self.truncated = true;
                let mut kept: Vec<TxHash> = fresh.keys().copied().collect();
                kept.sort();
                for hash in kept.into_iter().skip(room) {
                    fresh.remove(&hash);
                }
            }
            walk.run.advance(chunk.len() as u64, fresh.len() as u64);
            self.read(fresh, walk.across.is_some()).await;
            tracing::debug!(
                "chain {}: {} addresses gave {found} transactions in {} ms, read in {} ms",
                self.chain,
                chunk.len(),
                listed.as_millis(),
                began.elapsed().saturating_sub(listed).as_millis()
            );
        }
        Ok(())
    }

    async fn read(&mut self, fresh: HashMap<TxHash, MinedTx>, across: bool) {
        let mined: Vec<MinedTx> = fresh.values().cloned().collect();
        let mut grouped: HashMap<TxHash, Vec<(u32, Interaction)>> = HashMap::new();
        for (meta, slot, interaction) in self.explorer.classify(mined, None).await {
            grouped
                .entry(*meta.tx_hash())
                .or_default()
                .push((slot, interaction));
        }

        for (hash, mined) in fresh {
            let mut slotted = grouped.remove(&hash).unwrap_or_default();
            slotted.sort_by_key(|(slot, _)| *slot);
            let interactions: Vec<Interaction> = slotted
                .into_iter()
                .map(|(_, interaction)| interaction)
                .collect();
            let mut flow = flows::read(
                self.chain,
                &mined,
                &interactions,
                self.wrapped_native.as_ref(),
            );
            let mut crossings = if across {
                crossings::read(self.chain, &mined)
            } else {
                Vec::new()
            };
            if let Some(flow) = &mut flow {
                crossings.retain(|crossing| crossing.thread(flow));
            }
            self.known.insert(
                hash,
                Known {
                    mined,
                    interactions,
                    flow,
                    crossings,
                },
            );
        }
    }

    fn widen(&mut self, from: u64, to: u64) {
        if let Some((known_from, known_to)) = self.window {
            let wider = (known_from.min(from), known_to.max(to));
            if wider != (known_from, known_to) {
                self.window = Some(wider);
                self.fetched.clear();
            }
        }
    }

    async fn opening(
        &self,
        request: &ExploreRequest,
        owner: &EthAddress,
        asset: &Asset,
    ) -> Option<U256> {
        let balances = self.explorer.balances.as_ref()?;
        if self.window.is_some() {
            return None;
        }
        let Some(before) = request.span().from_block().checked_sub(1) else {
            return Some(U256::ZERO);
        };
        let token = match &asset.kind {
            AssetKind::Native => None,
            AssetKind::Token(token) => Some(token.eth()?),
            AssetKind::Issued(_) => return None,
        };
        match balances.balance_at(owner, token.as_ref(), before).await {
            Ok(found) => found,
            Err(error) => {
                tracing::debug!("no opening balance of {owner}: {error}");
                None
            }
        }
    }

    async fn graph(
        &self,
        traces: &[&TaintTrace],
        depth: &HashMap<Bucket, u32>,
        hops: u32,
        run: &BuildRun<'_>,
    ) -> Result<AddressGraph, ExploreError> {
        let (edges, nodes, cut) = self.draw(traces, depth, hops);
        let roots = depth
            .iter()
            .filter(|(_, depth)| **depth == 0)
            .filter_map(|(bucket, _)| self.local(bucket))
            .collect();
        let mut graph = self
            .explorer
            .assemble(
                Drawn {
                    lines: edges,
                    seen: nodes,
                    roots,
                    expanded: self.fetched.clone(),
                    truncated: self.truncated || cut,
                },
                run,
            )
            .await
            .map_err(ExploreError::Io)?;
        run.stage(BuildStage::Tags, 1);
        graph.tags = self.explorer.tagger.tag(&graph.edges, &graph.actors);
        run.advance(1, 0);
        Ok(graph)
    }

    fn local(&self, bucket: &Bucket) -> Option<EthAddress> {
        bucket
            .account()
            .filter(|account| account.chain() == self.chain)?
            .eth()
    }

    fn draw(
        &self,
        traces: &[&TaintTrace],
        depth: &HashMap<Bucket, u32>,
        hops: u32,
    ) -> (Vec<InteractionEdge>, HashMap<EthAddress, Walked>, bool) {
        let mut edges: HashMap<InteractionId, InteractionEdge> = HashMap::new();
        let mut nodes: HashMap<EthAddress, Walked> = depth
            .iter()
            .filter(|(_, depth)| **depth == 0)
            .filter_map(|(bucket, _)| self.local(bucket))
            .map(|address| {
                (
                    address,
                    Walked {
                        depth: 0,
                        budget: 0,
                    },
                )
            })
            .collect();
        let mut cut = false;
        let max_edges = self.explorer.limits.max_edges;

        let known_depth =
            |address: &EthAddress| depth.get(&Bucket::of_eth(self.chain, address)).copied();
        let depth_of = |address: &EthAddress, from: &EthAddress| {
            known_depth(address).unwrap_or_else(|| {
                known_depth(from).map_or(hops.saturating_add(1), |depth| depth.saturating_add(1))
            })
        };

        let mut place = |edge: InteractionEdge, ends: [(EthAddress, u32); 2]| {
            let id = edge.id();
            if !edges.contains_key(&id) && edges.len() >= max_edges {
                cut = true;
                return;
            }
            edges.insert(id, edge);
            for (address, depth) in ends {
                let walked = nodes.entry(address).or_insert(Walked { depth, budget: 0 });
                walked.depth = walked.depth.min(depth);
            }
        };

        for moved in traces.iter().flat_map(|traced| traced.moves()) {
            if !moved.kind().shown() {
                continue;
            }
            let Some(known) = self.known_of(moved.tx()) else {
                continue;
            };
            let Some(edge) = edge_of(moved, known) else {
                continue;
            };
            let ends = edge.endpoints().map(|(from, to)| (*from, *to));
            let from = self.local(moved.from()).or(ends.map(|(from, _)| from));
            let to = self.local(moved.to()).or(ends.map(|(_, to)| to));
            let (Some(from), Some(to)) = (from, to) else {
                continue;
            };
            let from_depth = depth_of(&from, &from);
            place(edge, [(from, from_depth), (to, depth_of(&to, &from))]);
        }

        for swap in traces.iter().flat_map(|traced| traced.swaps()) {
            let Some(known) = self.known_of(&swap.meta.tx) else {
                continue;
            };
            let Some(interaction) = known.interactions.get(swap.slot as usize) else {
                continue;
            };
            let Some((interactor, pool)) = interaction.endpoints().map(|(a, b)| (*a, *b)) else {
                continue;
            };
            let edge = InteractionEdge::new(
                TxMeta::from(known.mined.tx()),
                swap.slot,
                interaction.clone(),
            );
            let interactor_depth = depth_of(&interactor, &interactor);
            place(
                edge,
                [
                    (interactor, interactor_depth),
                    (pool, depth_of(&pool, &interactor)),
                ],
            );
        }

        (edges.into_values().collect(), nodes, cut)
    }

    fn known_of(&self, tx: &TxRef) -> Option<&Known> {
        if tx.chain() != self.chain {
            return None;
        }
        self.known.get(&tx.hash()?)
    }
}

impl<'a> Journey<'a> {
    fn flows(&self) -> Vec<TxFlow> {
        let mut flows: Vec<TxFlow> = self
            .legs
            .iter()
            .flat_map(|leg| leg.known.values())
            .filter_map(|known| known.flow.clone())
            .collect();
        taint::order(&mut flows);
        flows
    }

    async fn gather(
        &mut self,
        asking: impl IntoIterator<Item = Bucket>,
    ) -> Result<(), ExploreError> {
        let mut by_chain: HashMap<u64, Vec<EthAddress>> = HashMap::new();
        for account in asking
            .into_iter()
            .filter_map(|bucket| bucket.account().copied())
        {
            if let Some(address) = account.eth() {
                by_chain.entry(account.chain()).or_default().push(address);
            }
        }
        for leg in &mut self.legs {
            if let Some(asking) = by_chain.remove(&leg.chain) {
                leg.gather(&self.walk, asking).await?;
            }
        }
        Ok(())
    }

    async fn spread_forward(&mut self) -> Result<Spread<TaintTrace>, ExploreError> {
        let policy = self.walk.taint.policy;
        let mut scope = TaintScope {
            seeds: self.walk.seeds.clone(),
            tracked: Arc::new(self.walk.seeds.clone()),
            sinks: Arc::new(self.gathered.sinks.clone()),
            ..TaintScope::default()
        };
        let mut traced = TaintTrace::default();

        for hop in 0..=self.walk.hops {
            let asking: Vec<Bucket> = scope
                .tracked
                .iter()
                .filter(|address| !scope.sinks.contains(*address))
                .copied()
                .collect();
            self.gather(asking).await?;
            let mut flows = self.flows();
            scope.openings = self.gathered.openings.clone();
            traced = taint::trace(&flows, &scope, policy);
            let spending: HashSet<(Bucket, Asset)> = traced
                .moves()
                .iter()
                .filter(|moved| scope.tracked.contains(moved.from()))
                .filter(|moved| !self.walk.seeds.contains(moved.from()))
                .map(|moved| (*moved.from(), moved.asset().clone()))
                .collect();
            if self.open(spending).await {
                scope.openings = self.gathered.openings.clone();
                traced = taint::trace(&flows, &scope, policy);
            }
            let left: HashSet<Bucket> = traced
                .moves()
                .iter()
                .map(|moved| *moved.to())
                .filter(Bucket::is_bridge)
                .collect();
            if self.cross(Side::Departure, &left).await {
                flows = self.flows();
                traced = taint::trace(&flows, &scope, policy);
            }

            if hop == self.walk.hops {
                break;
            }
            let reached: Vec<Bucket> = traced.reached(&scope).collect();
            if reached.is_empty() {
                break;
            }
            let full = self
                .admit_reached(
                    Direction::Forward,
                    reached,
                    hop,
                    Arc::make_mut(&mut scope.tracked),
                    Arc::make_mut(&mut scope.sinks),
                )
                .await?;
            if full {
                break;
            }
        }

        self.gathered.sinks.extend(scope.sinks.iter().copied());
        Ok(Spread {
            traced,
            scope: Scope {
                tracked: scope.tracked,
                sinks: scope.sinks,
            },
        })
    }

    async fn spread_backward(&mut self) -> Result<Spread<Backtrace>, ExploreError> {
        let targets = self.walk.seeds;
        let mut tracked: HashSet<Bucket> = HashSet::new();
        let mut sinks = self.gathered.sinks.clone();

        for hop in 0..=self.walk.hops {
            let asking: Vec<Bucket> = targets
                .iter()
                .chain(tracked.iter())
                .filter(|address| !sinks.contains(*address))
                .copied()
                .collect();
            self.gather(asking).await?;
            let arrived: HashSet<Bucket> = taint::upstream(&self.flows(), targets, &tracked)
                .into_iter()
                .filter(Bucket::is_bridge)
                .collect();
            tracked.extend(arrived.iter().copied());
            self.cross(Side::Arrival, &arrived).await;

            if hop == self.walk.hops {
                break;
            }
            let reached: Vec<Bucket> = taint::upstream(&self.flows(), targets, &tracked)
                .into_iter()
                .filter(|address| !sinks.contains(address) && !address.is_nowhere())
                .filter(|address| !address.is_bridge())
                .collect();
            if reached.is_empty() {
                break;
            }
            if self
                .admit_reached(Direction::Backward, reached, hop, &mut tracked, &mut sinks)
                .await?
            {
                break;
            }
        }

        let flows = self.flows();
        let spending: HashSet<(Bucket, Asset)> =
            taint::spending(&flows, &tracked).into_keys().collect();
        self.open(spending).await;
        self.gathered.sinks.extend(sinks.iter().copied());
        let scope = Scope {
            tracked: Arc::new(tracked),
            sinks: Arc::new(sinks),
        };
        let traced = self
            .trace_back(Arc::new(flows), &scope, self.walk.taint.policy)
            .await?;
        Ok(Spread { traced, scope })
    }

    async fn trace_back(
        &self,
        flows: Arc<Vec<TxFlow>>,
        scope: &Scope,
        policy: TaintPolicy,
    ) -> Result<Backtrace, ExploreError> {
        let upstream = Upstream {
            targets: Arc::new(self.walk.seeds.clone()),
            tracked: scope.tracked.clone(),
            sinks: scope.sinks.clone(),
            openings: self.gathered.openings.clone(),
            policy,
            max_origins: self.walk.taint.max_origins,
        };
        tokio::task::spawn_blocking(move || taint::trace_back(&flows, &upstream))
            .await
            .map_err(|error| ExploreError::Io(io::Error::other(error)))
    }

    async fn cross(&mut self, side: Side, wanted: &HashSet<Bucket>) -> bool {
        let Some(across) = self.walk.across else {
            return false;
        };
        let mut open: Vec<(u64, u64, TxHash, Crossing)> = self
            .legs
            .iter()
            .flat_map(|leg| {
                leg.known
                    .iter()
                    .map(move |(hash, known)| (leg.chain, hash, known))
            })
            .flat_map(|(chain, hash, known)| {
                known.crossings.iter().map(move |crossing| {
                    (known.mined.tx().timestamp(), chain, *hash, crossing.clone())
                })
            })
            .filter(|(_, _, _, crossing)| {
                crossing.side == side
                    && wanted.contains(&crossing.bucket())
                    && !self.gathered.crossed.contains(&crossing.bucket())
            })
            .collect();
        open.sort_by_key(|(at, chain, hash, _)| (*at, *chain, *hash));
        let room = MAX_CROSSINGS.saturating_sub(self.gathered.links.len());
        let mut changed = false;
        for (at, chain, hash, crossing) in open.iter().skip(room) {
            self.gathered.crossed.insert(crossing.bucket());
            self.gathered.links.push(CrossingLink::new(
                crossing,
                LinkSide::new(*chain, *hash, *at, crossing),
                CrossingStatus::LimitReached,
                None,
            ));
        }
        open.truncate(room);

        let looking = Instant::now();
        let mut answers = futures::stream::iter(open)
            .map(|(at, chain, hash, crossing)| async move {
                let found = across.resolver.other_side(chain, &crossing, at).await;
                (at, chain, hash, crossing, found)
            })
            .buffered(CROSSINGS_AT_ONCE);
        let mut linked = Vec::new();
        while let Some(answer) = answers.next().await {
            linked.push(answer);
        }
        drop(answers);
        tracing::debug!(
            "{} bridge crossings were looked up in {} ms",
            linked.len(),
            looking.elapsed().as_millis()
        );
        for (at, chain, hash, crossing, found) in linked {
            self.gathered.crossed.insert(crossing.bucket());
            let near = LinkSide::new(chain, hash, at, &crossing);
            let mut status = found.status;
            let far = found.side.map(|far| {
                let there = LinkSide::new(
                    far.chain,
                    *far.mined.tx().tx_hash(),
                    far.mined.tx().timestamp(),
                    &far.crossing,
                );
                (there, far)
            });
            let there = match far {
                Some((there, far)) => {
                    if self
                        .arrive(crossing.bucket(), far.chain, far.mined, side, at)
                        .await
                    {
                        changed = true;
                    } else {
                        status = CrossingStatus::NotFollowed;
                    }
                    Some(there)
                }
                None => None,
            };
            self.gathered
                .links
                .push(CrossingLink::new(&crossing, near, status, there));
        }
        changed
    }

    async fn arrive(
        &mut self,
        order: Bucket,
        chain: u64,
        mined: MinedTx,
        side: Side,
        at: u64,
    ) -> bool {
        let Some(across) = self.walk.across else {
            return false;
        };
        let there = mined.tx().timestamp();
        let (from, to) = match side {
            Side::Departure => (
                at.min(there).saturating_sub(CLOCK_SLACK_SECS),
                there.saturating_add(across.reach_secs),
            ),
            Side::Arrival => (
                there.saturating_sub(across.reach_secs),
                at.max(there).saturating_add(CLOCK_SLACK_SECS),
            ),
        };
        if !self.legs.iter().any(|leg| leg.chain == chain) {
            let Some(peer) = across.peers.get(&chain) else {
                return false;
            };
            self.legs.push(Leg {
                chain,
                explorer: &peer.explorer,
                marker: peer.marker.as_ref(),
                wrapped_native: peer.wrapped_native,
                history: peer.history.as_deref(),
                window: Some((from, to)),
                oldest_first: side == Side::Departure,
                known: HashMap::new(),
                fetched: HashSet::new(),
                truncated: false,
            });
        }
        let Some(leg) = self.legs.iter_mut().find(|leg| leg.chain == chain) else {
            return false;
        };
        leg.widen(from, to);
        let hash = *mined.tx().tx_hash();
        if !leg.known.contains_key(&hash) {
            leg.read(HashMap::from([(hash, mined)]), true).await;
        }
        leg.known.get(&hash).is_some_and(|known| {
            known
                .crossings
                .iter()
                .any(|known| known.bucket() == order && known.side == side.other())
        })
    }

    async fn admit_reached(
        &mut self,
        direction: Direction,
        reached: Vec<Bucket>,
        hop: u32,
        tracked: &mut HashSet<Bucket>,
        sinks: &mut HashSet<Bucket>,
    ) -> Result<bool, ExploreError> {
        self.mark(&reached).await?;
        let mut contracts: HashSet<Bucket> = HashSet::new();
        for leg in &self.legs {
            let here: Vec<EthAddress> = reached
                .iter()
                .filter_map(|bucket| leg.local(bucket))
                .collect();
            if here.is_empty() {
                continue;
            }
            let labels = leg
                .explorer
                .label_provider
                .fetch_labels_for(&here)
                .await
                .map_err(ExploreError::Io)?;
            let vague: HashMap<EthAddress, _> = here
                .iter()
                .filter(|address| {
                    !self
                        .gathered
                        .marks
                        .contains_key(&Bucket::of_eth(leg.chain, address))
                })
                .filter(|address| {
                    labels
                        .get(*address)
                        .is_some_and(|labels| labels.iter().any(|label| !label.is_warning()))
                })
                .map(|address| (*address, None))
                .collect();
            if !vague.is_empty() {
                contracts.extend(
                    leg.explorer
                        .actors
                        .resolve(vague)
                        .await
                        .into_iter()
                        .filter(|(_, actor)| actor.is_contract())
                        .map(|(address, _)| Bucket::of_eth(leg.chain, &address)),
                );
            }
        }
        for address in reached {
            let stops = self.gathered.marks.get(&address).is_some_and(|marks| {
                marks.iter().any(|mark| {
                    mark.pooled()
                        || (direction == Direction::Backward
                            && mark.open()
                            && mark.risk >= Risk::High)
                })
            }) || contracts.contains(&address);
            if stops {
                sinks.insert(address);
                continue;
            }
            if tracked.len() >= self.walk.max_nodes {
                if let Some(leg) = self.legs.first_mut() {
                    leg.truncated = true;
                }
                return Ok(true);
            }
            tracked.insert(address);
            self.gathered.depth.entry(address).or_insert(hop + 1);
        }
        Ok(false)
    }

    async fn mark(&mut self, addresses: &[Bucket]) -> Result<(), ExploreError> {
        for leg in &self.legs {
            let here: Vec<EthAddress> = addresses
                .iter()
                .filter_map(|bucket| leg.local(bucket))
                .collect();
            if here.is_empty() {
                continue;
            }
            let found = leg.marker.marks(&here).await.map_err(ExploreError::Io)?;
            self.gathered.marks.extend(
                found
                    .into_iter()
                    .filter(|(_, marks)| !marks.is_empty())
                    .map(|(address, marks)| (Bucket::of_eth(leg.chain, &address), marks)),
            );
        }
        for bucket in addresses {
            if let Bucket::Bridge(crossing) = bucket {
                self.gathered
                    .marks
                    .insert(*bucket, vec![crossings::mark_of(crossing)]);
            }
        }
        Ok(())
    }

    async fn name_ends(
        &mut self,
        forward: &Option<Spread<TaintTrace>>,
        backward: &Option<Spread<Backtrace>>,
    ) -> Result<(), ExploreError> {
        let mut ends: HashSet<Bucket> = self.walk.seeds.clone();
        if let Some(spread) = forward {
            ends.extend(spread.traced.landed().iter().map(|landing| landing.address));
            ends.extend(spread.traced.held().iter().map(|(address, _, _)| *address));
        }
        if let Some(spread) = backward {
            ends.extend(
                spread
                    .traced
                    .origins()
                    .iter()
                    .map(|origin| *origin.address()),
            );
        }
        let mut ends: Vec<Bucket> = ends
            .into_iter()
            .filter(|address| !self.gathered.marks.contains_key(address))
            .collect();
        ends.sort();
        self.mark(&ends).await
    }

    async fn open(&mut self, wanted: HashSet<(Bucket, Asset)>) -> bool {
        let mut wanted: Vec<(Bucket, Asset)> = wanted
            .into_iter()
            .filter(|key| !self.gathered.asked.contains(key))
            .collect();
        wanted.sort();
        wanted.truncate(MAX_OPENINGS.saturating_sub(self.gathered.asked.len()));
        self.gathered.asked.extend(wanted.iter().cloned());

        let legs = &self.legs;
        let request = self.walk.request;
        let mut answers = futures::stream::iter(wanted)
            .map(|key| async move {
                let (leg, owner) = legs
                    .iter()
                    .find_map(|leg| leg.local(&key.0).map(|owner| (leg, owner)))?;
                let amount = leg.opening(request, &owner, &key.1).await?;
                Some((key, amount))
            })
            .buffer_unordered(OPENING_CONCURRENCY);
        let mut learned = Vec::new();
        while let Some(answer) = answers.next().await {
            learned.extend(answer);
        }
        drop(answers);
        if learned.is_empty() {
            return false;
        }
        Arc::make_mut(&mut self.gathered.openings).extend(learned);
        true
    }

    async fn compare(
        &self,
        forward: &Option<Spread<TaintTrace>>,
        backward: &Option<Spread<Backtrace>>,
    ) -> Result<Vec<Exposure>, ExploreError> {
        let flows = Arc::new(self.flows());
        let chosen = self.walk.taint.policy;
        let mut compared = Vec::new();
        for method in TaintMethod::ALL {
            if method == chosen.method {
                continue;
            }
            let policy = TaintPolicy { method, ..chosen };
            let there = forward.as_ref().map(|spread| {
                let scope = TaintScope {
                    seeds: self.walk.seeds.clone(),
                    tracked: spread.scope.tracked.clone(),
                    sinks: spread.scope.sinks.clone(),
                    openings: self.gathered.openings.clone(),
                    ..TaintScope::default()
                };
                taint::trace(&flows, &scope, policy)
            });
            let back = match backward {
                Some(spread) => Some(
                    self.trace_back(flows.clone(), &spread.scope, policy)
                        .await?,
                ),
                None => None,
            };
            compared.extend(measure(
                self.walk.seeds,
                &self.gathered.marks,
                method,
                there.as_ref(),
                back.as_ref(),
            ));
        }
        Ok(compared)
    }
}

fn measure(
    seeds: &HashSet<Bucket>,
    marks: &BucketMarks,
    method: TaintMethod,
    forward: Option<&TaintTrace>,
    backward: Option<&Backtrace>,
) -> Vec<Exposure> {
    let mut exposures = Vec::new();
    if let Some(trace) = forward {
        exposures.extend(exposure::forward(trace, seeds, marks, method));
    }
    if let Some(back) = backward {
        exposures.extend(exposure::backward(back, seeds, marks, method));
    }
    exposures
}

fn unopened(
    gathered: &Gathered,
    forward: &Option<Spread<TaintTrace>>,
    backward: &Option<Spread<Backtrace>>,
) -> Vec<(Bucket, Asset)> {
    let traces = forward
        .iter()
        .map(|spread| (&spread.traced, &spread.scope))
        .chain(
            backward
                .iter()
                .map(|spread| (spread.traced.trace(), &spread.scope)),
        );
    let mut found: HashSet<(Bucket, Asset)> = HashSet::new();
    for (trace, scope) in traces {
        for moved in trace.moves() {
            let key = (*moved.from(), moved.asset().clone());
            let seed = gathered.depth.get(moved.from()) == Some(&0);
            if !seed
                && !moved.from().is_bridge()
                && scope.tracked.contains(moved.from())
                && !gathered.openings.contains_key(&key)
            {
                found.insert(key);
            }
        }
    }
    let mut found: Vec<(Bucket, Asset)> = found.into_iter().collect();
    found.sort();
    found
}

fn gapped(request: &ExploreRequest) -> bool {
    let mut spans = request.spans().to_vec();
    spans.sort_by_key(|span| span.from_block());
    spans
        .windows(2)
        .any(|pair| pair[1].from_block() > pair[0].to_block().saturating_add(1))
}

fn edge_of(moved: &TaintedMove, known: &Known) -> Option<InteractionEdge> {
    if moved.slot() < SYNTHETIC_SLOT {
        let interaction = known.interactions.get(moved.slot() as usize)?;
        return Some(InteractionEdge::new(
            TxMeta::from(known.mined.tx()),
            moved.slot(),
            interaction.clone(),
        ));
    }

    let contract = |bucket: &Bucket| {
        known
            .crossings
            .iter()
            .find(|crossing| crossing.bucket() == *bucket)
            .map(|crossing| crossing.contract)
    };
    let interaction = Interaction::new(
        known.mined.receipt().clone(),
        InteractionKind::NativeTransfer(NativeTransfer::new(
            moved.from().eth().or_else(|| contract(moved.from()))?,
            moved.to().eth().or_else(|| contract(moved.to()))?,
            moved.amount(),
        )),
    );
    Some(InteractionEdge::new(
        TxMeta::from(known.mined.tx()),
        moved.slot(),
        interaction,
    ))
}
