use std::{
    collections::{HashMap, HashSet},
    io,
};

use alloy_primitives::{TxHash, U256};
use futures::StreamExt;

use domain::eth::{
    EthAddress, Interaction, InteractionEdge, InteractionId, InteractionKind, MinedTx,
    graph::NativeTransfer,
};
use domain::registry::Risk;

use super::{
    ASKING_CHUNK, AddressGraph, CANCELLED, Drawn, EthExplorer, Exploration, ExploreError,
    ExploreRequest, Ready, Walked,
};
use crate::eth::{
    build::{BuildRun, BuildStage},
    exposure::{self, Exposure},
    marks::{Marker, Marks},
    taint::{
        self, Asset, Backtrace, Direction, Openings, SYNTHETIC_SLOT, TaintMethod, TaintPolicy,
        TaintScope, TaintTrace, TaintedMove, TxFlow,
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

#[derive(Debug)]
pub struct TaintGraph {
    graph: AddressGraph,
    direction: TraceDirection,
    forward: Option<TaintTrace>,
    backward: Option<Backtrace>,
    seeds: Vec<EthAddress>,
    sinks: Vec<EthAddress>,
    marks: Marks,
    exposures: Vec<Exposure>,
    compared: Vec<Exposure>,
    unopened: Vec<(EthAddress, Asset)>,
    gapped: bool,
}

impl TaintGraph {
    pub fn marks(&self) -> &Marks {
        &self.marks
    }

    pub fn exposures(&self) -> &[Exposure] {
        &self.exposures
    }

    pub fn compared(&self) -> &[Exposure] {
        &self.compared
    }

    pub fn unopened(&self) -> &[(EthAddress, Asset)] {
        &self.unopened
    }

    pub fn gapped(&self) -> bool {
        self.gapped
    }

    pub fn graph(&self) -> &AddressGraph {
        &self.graph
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

    pub fn seeds(&self) -> &[EthAddress] {
        &self.seeds
    }

    pub fn sinks(&self) -> &[EthAddress] {
        &self.sinks
    }
}

struct Known {
    mined: MinedTx,
    interactions: Vec<Interaction>,
    flow: Option<TxFlow>,
}

#[derive(Default)]
struct Gathered {
    fetched: HashSet<EthAddress>,
    known: HashMap<TxHash, Known>,
    depth: HashMap<EthAddress, u32>,
    sinks: HashSet<EthAddress>,
    marks: Marks,
    openings: Openings,
    asked: HashSet<(EthAddress, Asset)>,
    truncated: bool,
}

struct Spread<T> {
    traced: T,
    scope: Scope,
}

struct Scope {
    tracked: HashSet<EthAddress>,
    sinks: HashSet<EthAddress>,
}

impl Gathered {
    fn flows(&self) -> Vec<TxFlow> {
        let mut flows: Vec<TxFlow> = self
            .known
            .values()
            .filter_map(|known| known.flow.clone())
            .collect();
        taint::order(&mut flows);
        flows
    }
}

struct Walk<'a> {
    request: &'a ExploreRequest,
    taint: &'a TraceRequest,
    run: &'a BuildRun<'a>,
    seeds: &'a HashSet<EthAddress>,
    hops: u32,
    marker: &'a dyn Marker,
}

impl EthExplorer {
    pub async fn trace(
        &self,
        request: ExploreRequest,
        taint: TraceRequest,
        marker: &dyn Marker,
    ) -> Result<Exploration<TaintGraph>, ExploreError> {
        if request.roots().is_empty() {
            return Err(ExploreError::NoRoots);
        }
        self.weigh(&request)?;
        let run = BuildRun::begin(self.builds.as_ref(), request.spans());
        let stop = run.stop_signal();
        let traced = tokio::select! {
            traced = self.follow(&request, &taint, &run, marker) => traced,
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
        let seeds: HashSet<EthAddress> =
            request.roots().iter().map(|root| *root.address()).collect();
        let walk = Walk {
            request,
            taint,
            run,
            seeds: &seeds,
            hops,
            marker,
        };
        let mut gathered = Gathered {
            depth: seeds.iter().map(|address| (*address, 0)).collect(),
            sinks: taint.stops.iter().copied().collect(),
            ..Gathered::default()
        };
        run.stage(BuildStage::Walk, 0);

        let forward = if taint.direction.forward() {
            Some(self.spread_forward(&walk, &mut gathered).await?)
        } else {
            None
        };
        let backward = if taint.direction.backward() {
            Some(self.spread_backward(&walk, &mut gathered).await?)
        } else {
            None
        };

        self.name_ends(&walk, &mut gathered, &forward, &backward)
            .await?;
        let exposures = measure(
            &seeds,
            &gathered.marks,
            taint.policy.method,
            forward.as_ref().map(|spread| &spread.traced),
            backward.as_ref().map(|spread| &spread.traced),
        );
        let compared = if taint.compare {
            compare(&walk, &gathered, &forward, &backward)
        } else {
            Vec::new()
        };
        let unopened = unopened(&gathered, &forward, &backward);
        let forward = forward.map(|spread| spread.traced);
        let backward = backward.map(|spread| spread.traced);

        let traces: Vec<&TaintTrace> = forward
            .iter()
            .chain(backward.iter().map(Backtrace::trace))
            .collect();
        let (edges, nodes, cut) = self.draw(&traces, &gathered.known, &gathered.depth, hops);
        let mut graph = self
            .assemble(
                Drawn {
                    lines: edges,
                    seen: nodes,
                    roots: seeds.clone(),
                    expanded: gathered.fetched.clone(),
                    truncated: gathered.truncated || cut,
                },
                run,
            )
            .await
            .map_err(ExploreError::Io)?;
        graph.filled = missing;
        run.stage(BuildStage::Tags, 1);
        graph.tags = self.tagger.tag(&graph.edges, &graph.actors);
        run.advance(1, 0);

        let mut seeds: Vec<EthAddress> = seeds.into_iter().collect();
        seeds.sort();
        let mut sinks: Vec<EthAddress> = gathered.sinks.into_iter().collect();
        sinks.sort();

        Ok(Exploration::Graph(Box::new(TaintGraph {
            graph,
            direction: taint.direction,
            forward,
            backward,
            seeds,
            sinks,
            marks: gathered.marks,
            exposures,
            compared,
            unopened,
            gapped: gapped(request),
        })))
    }

    async fn spread_forward(
        &self,
        walk: &Walk<'_>,
        gathered: &mut Gathered,
    ) -> Result<Spread<TaintTrace>, ExploreError> {
        let mut scope = TaintScope {
            seeds: walk.seeds.clone(),
            tracked: walk.seeds.clone(),
            sinks: gathered.sinks.clone(),
            ..TaintScope::default()
        };
        let mut traced = TaintTrace::default();

        for hop in 0..=walk.hops {
            let asking: Vec<EthAddress> = scope
                .tracked
                .iter()
                .filter(|address| !scope.sinks.contains(*address))
                .copied()
                .collect();
            self.gather(walk, asking, gathered).await?;
            let flows = gathered.flows();
            scope.openings = gathered.openings.clone();
            traced = taint::trace(&flows, &scope, walk.taint.policy);
            let spending: HashSet<(EthAddress, Asset)> = traced
                .moves()
                .iter()
                .filter(|moved| scope.tracked.contains(moved.from()))
                .filter(|moved| !walk.seeds.contains(moved.from()))
                .map(|moved| (*moved.from(), moved.asset().clone()))
                .collect();
            if self.open(walk, spending, gathered).await {
                scope.openings = gathered.openings.clone();
                traced = taint::trace(&flows, &scope, walk.taint.policy);
            }

            if hop == walk.hops {
                break;
            }
            let reached: Vec<EthAddress> = traced.reached(&scope).collect();
            if reached.is_empty() {
                break;
            }
            if self
                .admit_reached(
                    walk,
                    Direction::Forward,
                    reached,
                    hop,
                    (&mut scope.tracked, &mut scope.sinks),
                    gathered,
                )
                .await?
            {
                break;
            }
        }

        gathered.sinks.extend(scope.sinks.iter().copied());
        Ok(Spread {
            traced,
            scope: Scope {
                tracked: scope.tracked,
                sinks: scope.sinks,
            },
        })
    }

    async fn spread_backward(
        &self,
        walk: &Walk<'_>,
        gathered: &mut Gathered,
    ) -> Result<Spread<Backtrace>, ExploreError> {
        let targets = walk.seeds;
        let mut tracked: HashSet<EthAddress> = HashSet::new();
        let mut sinks = gathered.sinks.clone();

        for hop in 0..=walk.hops {
            let asking: Vec<EthAddress> = targets
                .iter()
                .chain(tracked.iter())
                .filter(|address| !sinks.contains(*address))
                .copied()
                .collect();
            self.gather(walk, asking, gathered).await?;

            if hop == walk.hops {
                break;
            }
            let reached: Vec<EthAddress> = taint::upstream(&gathered.flows(), targets, &tracked)
                .into_iter()
                .filter(|address| !sinks.contains(address) && *address != EthAddress::ZERO)
                .collect();
            if reached.is_empty() {
                break;
            }
            if self
                .admit_reached(
                    walk,
                    Direction::Backward,
                    reached,
                    hop,
                    (&mut tracked, &mut sinks),
                    gathered,
                )
                .await?
            {
                break;
            }
        }

        let flows = gathered.flows();
        let spending: HashSet<(EthAddress, Asset)> =
            taint::spending(&flows, &tracked).into_keys().collect();
        self.open(walk, spending, gathered).await;
        let traced = taint::trace_back(
            &flows,
            targets,
            &tracked,
            &sinks,
            &gathered.openings,
            walk.taint.policy,
            walk.taint.max_origins,
        );
        gathered.sinks.extend(sinks.iter().copied());
        Ok(Spread {
            traced,
            scope: Scope { tracked, sinks },
        })
    }

    async fn admit_reached(
        &self,
        walk: &Walk<'_>,
        direction: Direction,
        reached: Vec<EthAddress>,
        hop: u32,
        (tracked, sinks): (&mut HashSet<EthAddress>, &mut HashSet<EthAddress>),
        gathered: &mut Gathered,
    ) -> Result<bool, ExploreError> {
        self.mark(walk, &reached, gathered).await?;
        let labels = self
            .label_provider
            .fetch_labels_for(&reached)
            .await
            .map_err(ExploreError::Io)?;
        let vague: HashMap<EthAddress, _> = reached
            .iter()
            .filter(|address| !gathered.marks.contains_key(*address))
            .filter(|address| {
                labels
                    .get(*address)
                    .is_some_and(|labels| labels.iter().any(|label| !label.is_warning()))
            })
            .map(|address| (*address, None))
            .collect();
        let named = if vague.is_empty() {
            HashMap::new()
        } else {
            self.actors.resolve(vague).await
        };
        for address in reached {
            let stops = gathered.marks.get(&address).is_some_and(|marks| {
                marks.iter().any(|mark| {
                    mark.pooled()
                        || (direction == Direction::Backward
                            && mark.open()
                            && mark.risk >= Risk::High)
                })
            }) || named.get(&address).is_some_and(|actor| actor.is_contract());
            if stops {
                sinks.insert(address);
                continue;
            }
            if tracked.len() >= self.limits.max_nodes {
                gathered.truncated = true;
                return Ok(true);
            }
            tracked.insert(address);
            gathered.depth.entry(address).or_insert(hop + 1);
        }
        Ok(false)
    }

    async fn mark(
        &self,
        walk: &Walk<'_>,
        addresses: &[EthAddress],
        gathered: &mut Gathered,
    ) -> Result<(), ExploreError> {
        let found = walk
            .marker
            .marks(addresses)
            .await
            .map_err(ExploreError::Io)?;
        gathered
            .marks
            .extend(found.into_iter().filter(|(_, marks)| !marks.is_empty()));
        Ok(())
    }

    async fn name_ends(
        &self,
        walk: &Walk<'_>,
        gathered: &mut Gathered,
        forward: &Option<Spread<TaintTrace>>,
        backward: &Option<Spread<Backtrace>>,
    ) -> Result<(), ExploreError> {
        let mut ends: HashSet<EthAddress> = walk.seeds.clone();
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
        let mut ends: Vec<EthAddress> = ends
            .into_iter()
            .filter(|address| !gathered.marks.contains_key(address))
            .collect();
        ends.sort();
        self.mark(walk, &ends, gathered).await
    }

    async fn open(
        &self,
        walk: &Walk<'_>,
        wanted: HashSet<(EthAddress, Asset)>,
        gathered: &mut Gathered,
    ) -> bool {
        let Some(balances) = &self.balances else {
            return false;
        };
        let start = walk.request.span().from_block();
        let mut wanted: Vec<(EthAddress, Asset)> = wanted
            .into_iter()
            .filter(|key| !gathered.asked.contains(key))
            .collect();
        wanted.sort_by_key(|(address, asset)| (*address, taint::asset_order(asset)));
        wanted.truncate(MAX_OPENINGS.saturating_sub(gathered.asked.len()));
        gathered.asked.extend(wanted.iter().cloned());

        let mut answers = futures::stream::iter(wanted)
            .map(|key| async move {
                let Some(before) = start.checked_sub(1) else {
                    return Some((key, U256::ZERO));
                };
                let token = match &key.1 {
                    Asset::Native => None,
                    Asset::Token(token) => Some(token),
                    Asset::Issued(_) => return None,
                };
                match balances.balance_at(&key.0, token, before).await {
                    Ok(found) => found.map(|amount| (key, amount)),
                    Err(error) => {
                        tracing::debug!("no opening balance of {}: {error}", key.0);
                        None
                    }
                }
            })
            .buffer_unordered(OPENING_CONCURRENCY);
        let mut learned = false;
        while let Some(answer) = answers.next().await {
            if let Some((key, amount)) = answer {
                gathered.openings.insert(key, amount);
                learned = true;
            }
        }
        learned
    }

    async fn gather(
        &self,
        walk: &Walk<'_>,
        mut asking: Vec<EthAddress>,
        gathered: &mut Gathered,
    ) -> Result<(), ExploreError> {
        asking.retain(|address| !gathered.fetched.contains(address));
        asking.sort();
        asking.dedup();
        gathered.fetched.extend(asking.iter().copied());
        walk.run.grow(asking.len() as u64);

        for chunk in asking.chunks(ASKING_CHUNK) {
            let room = self.limits.max_edges.saturating_sub(gathered.known.len());
            let (touched, cut) = self
                .touching(chunk, walk.request.spans(), self.limits.max_edges)
                .await
                .map_err(ExploreError::Io)?;
            gathered.truncated |= cut;

            let mut fresh: HashMap<TxHash, MinedTx> = HashMap::new();
            for mined in touched {
                let hash = *mined.tx().tx_hash();
                if !gathered.known.contains_key(&hash) {
                    fresh.insert(hash, mined);
                }
            }

            if fresh.len() > room {
                gathered.truncated = true;
                let mut kept: Vec<TxHash> = fresh.keys().copied().collect();
                kept.sort();
                for hash in kept.into_iter().skip(room) {
                    fresh.remove(&hash);
                }
            }
            walk.run.advance(chunk.len() as u64, fresh.len() as u64);
            self.read_flows(fresh, walk.taint, &mut gathered.known)
                .await;
        }
        Ok(())
    }

    async fn read_flows(
        &self,
        fresh: HashMap<TxHash, MinedTx>,
        taint: &TraceRequest,
        known: &mut HashMap<TxHash, Known>,
    ) {
        let mined: Vec<MinedTx> = fresh.values().cloned().collect();
        let mut grouped: HashMap<TxHash, Vec<(u32, Interaction)>> = HashMap::new();
        for (meta, slot, interaction) in self.classify(mined, None).await {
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
            let flow = TxFlow::read(&mined, &interactions, taint.wrapped_native.as_ref());
            known.insert(
                hash,
                Known {
                    mined,
                    interactions,
                    flow,
                },
            );
        }
    }

    fn draw(
        &self,
        traces: &[&TaintTrace],
        known: &HashMap<TxHash, Known>,
        depth: &HashMap<EthAddress, u32>,
        hops: u32,
    ) -> (Vec<InteractionEdge>, HashMap<EthAddress, Walked>, bool) {
        let mut edges: HashMap<InteractionId, InteractionEdge> = HashMap::new();
        let mut nodes: HashMap<EthAddress, Walked> = depth
            .iter()
            .filter(|(_, depth)| **depth == 0)
            .map(|(address, _)| {
                (
                    *address,
                    Walked {
                        depth: 0,
                        budget: 0,
                    },
                )
            })
            .collect();
        let mut cut = false;

        let depth_of = |address: &EthAddress, from: &EthAddress| {
            depth.get(address).copied().unwrap_or_else(|| {
                depth
                    .get(from)
                    .map_or(hops.saturating_add(1), |depth| depth.saturating_add(1))
            })
        };

        let mut place = |edge: InteractionEdge, ends: [(EthAddress, u32); 2]| {
            let id = edge.id();
            if !edges.contains_key(&id) && edges.len() >= self.limits.max_edges {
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
            let Some(known) = known.get(moved.tx_hash()) else {
                continue;
            };
            let Some(edge) = edge_of(moved, known) else {
                continue;
            };
            let from = *moved.from();
            let to = *moved.to();
            let from_depth = depth_of(&from, &from);
            place(edge, [(from, from_depth), (to, depth_of(&to, &from))]);
        }

        for swap in traces.iter().flat_map(|traced| traced.swaps()) {
            let Some(known) = known.get(swap.meta.tx_hash()) else {
                continue;
            };
            let Some(interaction) = known.interactions.get(swap.slot as usize) else {
                continue;
            };
            let Some((interactor, pool)) = interaction.endpoints().map(|(a, b)| (*a, *b)) else {
                continue;
            };
            let edge = InteractionEdge::new(swap.meta.clone(), swap.slot, interaction.clone());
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
}

fn measure(
    seeds: &HashSet<EthAddress>,
    marks: &Marks,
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

fn compare(
    walk: &Walk<'_>,
    gathered: &Gathered,
    forward: &Option<Spread<TaintTrace>>,
    backward: &Option<Spread<Backtrace>>,
) -> Vec<Exposure> {
    let flows = gathered.flows();
    let chosen = walk.taint.policy;
    TaintMethod::ALL
        .into_iter()
        .filter(|method| *method != chosen.method)
        .flat_map(|method| {
            let policy = TaintPolicy { method, ..chosen };
            let there = forward.as_ref().map(|spread| {
                let scope = TaintScope {
                    seeds: walk.seeds.clone(),
                    tracked: spread.scope.tracked.clone(),
                    sinks: spread.scope.sinks.clone(),
                    openings: gathered.openings.clone(),
                    ..TaintScope::default()
                };
                taint::trace(&flows, &scope, policy)
            });
            let back = backward.as_ref().map(|spread| {
                taint::trace_back(
                    &flows,
                    walk.seeds,
                    &spread.scope.tracked,
                    &spread.scope.sinks,
                    &gathered.openings,
                    policy,
                    walk.taint.max_origins,
                )
            });
            measure(
                walk.seeds,
                &gathered.marks,
                method,
                there.as_ref(),
                back.as_ref(),
            )
        })
        .collect()
}

fn unopened(
    gathered: &Gathered,
    forward: &Option<Spread<TaintTrace>>,
    backward: &Option<Spread<Backtrace>>,
) -> Vec<(EthAddress, Asset)> {
    let traces = forward
        .iter()
        .map(|spread| (&spread.traced, &spread.scope))
        .chain(
            backward
                .iter()
                .map(|spread| (spread.traced.trace(), &spread.scope)),
        );
    let mut found: HashSet<(EthAddress, Asset)> = HashSet::new();
    for (trace, scope) in traces {
        for moved in trace.moves() {
            let key = (*moved.from(), moved.asset().clone());
            let seed = gathered.depth.get(moved.from()) == Some(&0);
            if !seed
                && scope.tracked.contains(moved.from())
                && !gathered.openings.contains_key(&key)
            {
                found.insert(key);
            }
        }
    }
    let mut found: Vec<(EthAddress, Asset)> = found.into_iter().collect();
    found.sort_by_key(|(address, asset)| (*address, taint::asset_order(asset)));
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
            moved.meta().clone(),
            moved.slot(),
            interaction.clone(),
        ));
    }

    let interaction = Interaction::new(
        known.mined.receipt().clone(),
        InteractionKind::NativeTransfer(NativeTransfer::new(
            *moved.from(),
            *moved.to(),
            moved.amount(),
        )),
    );
    Some(InteractionEdge::new(
        moved.meta().clone(),
        moved.slot(),
        interaction,
    ))
}
