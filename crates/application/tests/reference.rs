use std::{
    collections::HashMap,
    fmt::Write as _,
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use alloy_primitives::{B256, Bytes, TxHash, U256, keccak256};

use application::{
    BoxStream,
    eth::{
        ActorResolver, EthExplorer, EthRpcSource, EthTxSource, Exploration, ExploreLimits,
        ExploreRequest, FetchingTxIndex, GraphRoot, LabelProvider, PoolRegistry, TaintGraph,
        TraceDirection, TraceRequest, classificator::FulliestEthTxClassificator,
        exposure::Exposure, marks::LabelMarker, native_moves::NativeMoves,
    },
    taint::{Asset, TaintMethod, TaintPolicy, TaintTrace},
};
use domain::chain::{AssetKind, Bucket};
use domain::eth::{
    Actor, ActorHint, AddressLabel, BlockRange, BlockRef, ContractAction, EthAddress, EthLog,
    EthReceipt, EthTx, InteractionEdge, InteractionKind, IssuedAsset, MinedTx, NativeMove,
    PoolCandidate, PoolInfo, PoolKey, SwapFamily, Tag, TagSource, TagSubject,
};

const WRAPPED: u8 = 0xe1;
const DOLLAR: u8 = 0xe2;
const COIN: u8 = 0xe3;
const POOL: u8 = 0xe4;
const ROUTER: u8 = 0xe5;
const EXCHANGE: u8 = 0xe6;
const WALLETS: u64 = 14;
const FIRST: u64 = 1_000;
const TXS: u64 = 220;

#[derive(Clone, Copy, PartialEq)]
enum Family {
    Evm,
    Tron,
}

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % sides
    }

    fn wallet(&mut self) -> EthAddress {
        account(self.roll(WALLETS) as u8 + 1)
    }

    fn amount(&mut self) -> U256 {
        U256::from(self.roll(90_000) + 10_000)
    }
}

fn account(byte: u8) -> EthAddress {
    EthAddress::from([byte; 20])
}

fn topic(address: EthAddress) -> B256 {
    address.address().into_word()
}

fn words(values: &[U256]) -> Bytes {
    values
        .iter()
        .flat_map(|value| value.to_be_bytes::<32>())
        .collect::<Vec<u8>>()
        .into()
}

fn token_log(token: u8, from: EthAddress, to: EthAddress, amount: U256) -> EthLog {
    EthLog::new(
        account(token),
        vec![
            keccak256("Transfer(address,address,uint256)"),
            topic(from),
            topic(to),
        ],
        words(&[amount]),
    )
}

fn approval_log(token: u8, owner: EthAddress, spender: EthAddress, amount: U256) -> EthLog {
    EthLog::new(
        account(token),
        vec![
            keccak256("Approval(address,address,uint256)"),
            topic(owner),
            topic(spender),
        ],
        words(&[amount]),
    )
}

fn wrapping_log(signature: &str, holder: EthAddress, amount: U256) -> EthLog {
    EthLog::new(
        account(WRAPPED),
        vec![keccak256(signature), topic(holder)],
        words(&[amount]),
    )
}

fn swap_log(to: EthAddress, dollar_in: U256, wrapped_out: U256) -> EthLog {
    EthLog::new(
        account(POOL),
        vec![
            keccak256("Swap(address,uint256,uint256,uint256,uint256,address)"),
            topic(account(ROUTER)),
            topic(to),
        ],
        words(&[dollar_in, U256::ZERO, U256::ZERO, wrapped_out]),
    )
}

struct World {
    mined: Vec<MinedTx>,
    moves: HashMap<TxHash, Vec<NativeMove>>,
}

fn world(family: Family) -> World {
    let mut dice = Dice(if family == Family::Evm { 17 } else { 29 });
    let mut mined = Vec::new();
    let mut moves = HashMap::new();
    let call = Bytes::from_static(&[0xde, 0xad, 0xbe, 0xef, 1, 2]);
    let transfer_call = Bytes::from_static(&[0xa9, 0x05, 0x9c, 0xbb]);

    for number in 0..TXS {
        let hash = TxHash::from(U256::from(number + 1));
        let block = FIRST + number / 3;
        let (from, to) = (dice.wallet(), dice.wallet());
        let amount = dice.amount();
        let builder = EthTx::builder()
            .tx_hash(hash)
            .block_number(block)
            .timestamp(1_700_000_000 + block * 12)
            .from(from);
        let failed = dice.roll(17) == 0;
        let kinds = if family == Family::Evm { 9 } else { 12 };
        let mut created = None;
        let (tx, logs) = match dice.roll(kinds) {
            0 | 1 => (
                builder.to(to).amount(amount).data(Bytes::new()).build(),
                Vec::new(),
            ),
            2 | 3 => {
                let token = if dice.roll(2) == 0 { DOLLAR } else { COIN };
                (
                    builder
                        .to(account(token))
                        .amount(U256::ZERO)
                        .data(transfer_call.clone())
                        .build(),
                    vec![token_log(token, from, to, amount)],
                )
            }
            4 => {
                let out = dice.amount();
                (
                    builder
                        .to(account(ROUTER))
                        .amount(U256::ZERO)
                        .data(call.clone())
                        .build(),
                    vec![
                        token_log(DOLLAR, from, account(POOL), amount),
                        token_log(WRAPPED, account(POOL), to, out),
                        swap_log(to, amount, out),
                    ],
                )
            }
            5 => {
                let out = dice.amount();
                if dice.roll(2) == 0 {
                    moves.insert(
                        hash,
                        vec![
                            NativeMove {
                                from: account(WRAPPED),
                                to: account(ROUTER),
                                amount: out,
                            },
                            NativeMove {
                                from: account(ROUTER),
                                to: from,
                                amount: out,
                            },
                        ],
                    );
                }
                (
                    builder
                        .to(account(ROUTER))
                        .amount(U256::ZERO)
                        .data(call.clone())
                        .build(),
                    vec![
                        token_log(DOLLAR, from, account(POOL), amount),
                        token_log(WRAPPED, account(POOL), account(ROUTER), out),
                        swap_log(account(ROUTER), amount, out),
                        wrapping_log("Withdrawal(address,uint256)", account(ROUTER), out),
                    ],
                )
            }
            6 => {
                let deposit = dice.roll(2) == 0;
                (
                    builder
                        .to(account(WRAPPED))
                        .amount(if deposit { amount } else { U256::ZERO })
                        .data(call.clone())
                        .build(),
                    vec![wrapping_log(
                        if deposit {
                            "Deposit(address,uint256)"
                        } else {
                            "Withdrawal(address,uint256)"
                        },
                        from,
                        amount,
                    )],
                )
            }
            7 => {
                let half = amount / U256::from(2);
                moves.insert(
                    hash,
                    vec![
                        NativeMove {
                            from: account(ROUTER),
                            to,
                            amount: half,
                        },
                        NativeMove {
                            from: account(ROUTER),
                            to: account(EXCHANGE),
                            amount: amount - half,
                        },
                    ],
                );
                (
                    builder
                        .to(account(ROUTER))
                        .amount(amount)
                        .data(call.clone())
                        .build(),
                    vec![approval_log(COIN, from, account(ROUTER), U256::MAX)],
                )
            }
            8 => {
                if dice.roll(3) == 0 {
                    created = Some(account(0xa0 + dice.roll(8) as u8));
                    (
                        builder.amount(U256::ZERO).data(call.clone()).build(),
                        Vec::new(),
                    )
                } else {
                    (
                        builder
                            .to(account(EXCHANGE))
                            .amount(amount)
                            .data(Bytes::new())
                            .build(),
                        Vec::new(),
                    )
                }
            }
            9 => (
                builder
                    .to(to)
                    .amount(amount)
                    .data(Bytes::new())
                    .asset(IssuedAsset::new("1002000".to_owned(), "BTT".to_owned(), 6))
                    .build(),
                Vec::new(),
            ),
            10 => (
                builder
                    .to(to)
                    .amount(amount)
                    .data(Bytes::new())
                    .action("DelegateResource/ENERGY".to_owned())
                    .build(),
                Vec::new(),
            ),
            _ => (
                builder
                    .amount(amount)
                    .data(Bytes::new())
                    .action("FreezeBalanceV2".to_owned())
                    .build(),
                Vec::new(),
            ),
        };
        let logs = if failed { Vec::new() } else { logs };
        mined.push(MinedTx::new(tx, EthReceipt::new(!failed, created, logs)));
    }
    World { mined, moves }
}

struct Chain(World);

#[async_trait::async_trait]
impl EthTxSource for Chain {
    async fn txs(&self, from: u64, to: u64) -> BoxStream<'_, Result<MinedTx, io::Error>> {
        Box::pin(futures::stream::iter(
            self.0
                .mined
                .iter()
                .filter(move |mined| (from..=to).contains(&mined.tx().block_number()))
                .cloned()
                .map(Ok),
        ))
    }
}

#[async_trait::async_trait]
impl EthRpcSource for Chain {
    async fn head_block(&self) -> Result<u64, io::Error> {
        Ok(FIRST + TXS)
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

    async fn native_moves(&self, tx: &TxHash) -> Result<Option<Vec<NativeMove>>, io::Error> {
        Ok(self.0.moves.get(tx).cloned())
    }

    async fn balance_at(
        &self,
        owner: &EthAddress,
        token: Option<&EthAddress>,
        _: u64,
    ) -> Result<Option<U256>, io::Error> {
        let byte = u64::from(owner.address()[0]);
        Ok((byte % 3 != 0).then(|| U256::from(byte * if token.is_some() { 700 } else { 1_100 })))
    }
}

struct OnePool;

#[async_trait::async_trait]
impl PoolRegistry for OnePool {
    async fn resolve(&self, wanted: &[PoolCandidate]) -> HashMap<PoolKey, PoolInfo> {
        wanted
            .iter()
            .map(|candidate| {
                (
                    *candidate.key(),
                    PoolInfo::new(
                        *candidate.key(),
                        SwapFamily::UniswapV2,
                        "Uniswap V2".to_owned(),
                        vec![account(DOLLAR), account(WRAPPED)],
                        Some(3_000),
                        None,
                        TagSource::heuristic("pool_registry.uniswap_v2", 1),
                    ),
                )
            })
            .collect()
    }
}

struct Nobody;

#[async_trait::async_trait]
impl ActorResolver for Nobody {
    async fn resolve(
        &self,
        _: HashMap<EthAddress, Option<ActorHint>>,
    ) -> HashMap<EthAddress, Actor> {
        HashMap::new()
    }
}

struct Labels;

#[async_trait::async_trait]
impl LabelProvider for Labels {
    fn source(&self) -> &str {
        "reference"
    }

    async fn fetch_labels_for(
        &self,
        addresses: &[EthAddress],
    ) -> Result<HashMap<EthAddress, Vec<AddressLabel>>, io::Error> {
        Ok(addresses
            .iter()
            .map(|address| {
                let labels = if *address == account(EXCHANGE) {
                    vec![AddressLabel::new(
                        "Binance: Hot Wallet".to_owned(),
                        "reference".to_owned(),
                    )]
                } else {
                    Vec::new()
                };
                (*address, labels)
            })
            .collect())
    }
}

fn explorer(family: Family) -> EthExplorer {
    let chain = Arc::new(Chain(world(family)));
    let classificator =
        FulliestEthTxClassificator::with_pools(Arc::new(OnePool), Some(account(WRAPPED)))
            .with_native_moves(NativeMoves::new(chain.clone(), None));
    let explorer = EthExplorer::new(
        Arc::new(FetchingTxIndex::new(chain.clone())),
        chain.clone(),
        Arc::new(classificator),
        Arc::new(Nobody),
        Arc::new(Labels),
        ExploreLimits::default(),
    );
    if family == Family::Evm {
        explorer.with_balances(chain)
    } else {
        explorer
    }
}

fn span() -> BlockRange {
    BlockRange::new(FIRST, FIRST + TXS)
}

fn rooted(depth: u32) -> ExploreRequest {
    ExploreRequest::new(
        vec![
            GraphRoot::new(account(1), depth),
            GraphRoot::new(account(2), depth),
        ],
        span(),
        true,
    )
}

fn unfold<G>(found: Exploration<G>) -> G {
    match found {
        Exploration::Graph(graph) => *graph,
        Exploration::RpcNeeded(_) => panic!("the reference chain needs no confirmation"),
    }
}

fn asset(asset: &Asset) -> String {
    match &asset.kind {
        AssetKind::Native => "native".to_owned(),
        AssetKind::Token(token) => format!("token {}", token.eth().unwrap()),
        AssetKind::Issued(id) => format!("issued {id}"),
    }
}

fn place(bucket: &Bucket) -> String {
    bucket.eth().unwrap().to_string()
}

fn kind(kind: &InteractionKind) -> String {
    match kind {
        InteractionKind::Protocol => "protocol".to_owned(),
        InteractionKind::NativeTransfer(moved) => format!(
            "native{} {}",
            if moved.is_inner() { " inner" } else { "" },
            moved.amount()
        ),
        InteractionKind::AssetTransfer(moved) => {
            format!("issued {} {}", moved.asset().id(), moved.amount())
        }
        InteractionKind::SystemAction {
            action, amount, to, ..
        } => {
            format!("system {action} {amount} to {to:?}")
        }
        InteractionKind::ContractDeployment { .. } => "deployment".to_owned(),
        InteractionKind::ContractInteraction {
            contract_interaction_type,
            contract_address,
            ..
        } => match contract_interaction_type {
            ContractAction::Erc20Transfer { token, amount, .. } => {
                format!("token {token} {amount} via {contract_address}")
            }
            ContractAction::Approval { token, amount, .. } => format!("approval {token} {amount}"),
            ContractAction::Swap(swap) => format!(
                "swap {} {} to {} {}",
                swap.token_in(),
                swap.amount_in(),
                swap.token_out(),
                swap.amount_out()
            ),
            ContractAction::Wrap(wrapping) => {
                format!("wrap {} {}", wrapping.token, wrapping.amount)
            }
            ContractAction::Unwrap(wrapping) => {
                format!("unwrap {} {}", wrapping.token, wrapping.amount)
            }
            ContractAction::Other { selector } => format!("call {selector:?}"),
        },
    }
}

fn edge(edge: &InteractionEdge) -> String {
    let interaction = edge.interaction();
    let ends = edge
        .endpoints()
        .map_or_else(String::new, |(from, to)| format!("{from} -> {to}"));
    let settled = interaction
        .settlement()
        .map_or_else(String::new, |settled| {
            format!(
                " settled {} {} {} to {} {:?}",
                settled.payer(),
                settled.token_in(),
                settled.amount_in(),
                settled.token_out(),
                settled.received()
            )
        });
    format!(
        "{} {} {:#x}/{} {ends} {} ok={} unknown={}{settled}",
        edge.meta().block_number(),
        edge.meta().timestamp(),
        U256::from_be_bytes(edge.meta().tx_hash().0),
        edge.slot(),
        kind(interaction.kind()),
        interaction.receipt().succeeded(),
        interaction.inner_unknown(),
    )
}

fn tag(tag: &Tag) -> String {
    let subject = match tag.subject() {
        TagSubject::Address(address) => address.to_string(),
        TagSubject::Tx(hash) => hash.to_string(),
    };
    let mut evidence: Vec<String> = tag.evidence().iter().map(ToString::to_string).collect();
    evidence.sort();
    format!(
        "{subject} {} {:.4} {:?} {} {evidence:?}",
        tag.key(),
        tag.confidence(),
        tag.source(),
        tag.note()
    )
}

fn section(out: &mut String, title: &str, mut lines: Vec<String>) {
    lines.sort();
    let _ = writeln!(out, "## {title} {}", lines.len());
    for line in lines {
        let _ = writeln!(out, "{line}");
    }
}

fn graph(out: &mut String, graph: &application::eth::AddressGraph) {
    let _ = writeln!(out, "truncated {}", graph.truncated());
    section(
        out,
        "nodes",
        graph
            .nodes()
            .iter()
            .map(|node| {
                format!(
                    "{} depth={} root={} expanded={} labels={:?}",
                    node.address(),
                    node.depth(),
                    node.root(),
                    node.expanded(),
                    node.actor()
                        .labels()
                        .iter()
                        .map(|label| label.value())
                        .collect::<Vec<_>>()
                )
            })
            .collect(),
    );
    section(out, "edges", graph.edges().iter().map(edge).collect());
    section(out, "tags", graph.tags().iter().map(tag).collect());
}

fn trace(out: &mut String, title: &str, trace: &TaintTrace) {
    section(
        out,
        &format!("{title} moves"),
        trace
            .moves()
            .iter()
            .map(|moved| {
                format!(
                    "{:#x}/{} {} {} {} -> {} {} of {} {}bps",
                    U256::from_be_bytes(moved.tx().hash().unwrap().0),
                    moved.slot(),
                    moved.kind().as_str(),
                    asset(moved.asset()),
                    place(moved.from()),
                    place(moved.to()),
                    moved.tainted(),
                    moved.amount(),
                    moved.share_bps()
                )
            })
            .collect(),
    );
    section(
        out,
        &format!("{title} held"),
        trace
            .held()
            .iter()
            .map(|(address, held, holding)| {
                format!(
                    "{} {} {} of {}",
                    place(address),
                    asset(held),
                    holding.tainted(),
                    holding.total()
                )
            })
            .collect(),
    );
    section(
        out,
        &format!("{title} landed"),
        trace
            .landed()
            .iter()
            .map(|landing| {
                format!(
                    "{} {} {} {}..{}",
                    place(&landing.address),
                    asset(&landing.asset),
                    landing.tainted,
                    landing.first,
                    landing.last
                )
            })
            .collect(),
    );
    section(
        out,
        &format!("{title} swaps"),
        trace
            .swaps()
            .iter()
            .map(|swap| {
                format!(
                    "{:#x}/{} {}",
                    U256::from_be_bytes(swap.meta.tx.hash().unwrap().0),
                    swap.slot,
                    place(&swap.pool)
                )
            })
            .collect(),
    );
}

fn exposures(out: &mut String, title: &str, exposures: &[Exposure]) {
    section(
        out,
        title,
        exposures
            .iter()
            .map(|exposure| {
                let mut rows: Vec<String> = exposure
                    .rows
                    .iter()
                    .map(|row| {
                        format!(
                            "{} {:?} {} {}bps {:?} {:?} {:?}",
                            place(&row.address),
                            row.standing.as_str(),
                            row.amount,
                            row.share_bps,
                            row.hops,
                            row.first,
                            row.last
                        )
                    })
                    .collect();
                rows.sort();
                let mut shares: Vec<String> = exposure
                    .categories
                    .iter()
                    .map(|share| {
                        format!(
                            "{} {:?} {} {}bps {} {:?} {}",
                            share.category,
                            share.risk,
                            share.amount,
                            share.share_bps,
                            share.direct,
                            share.nearest,
                            share.addresses
                        )
                    })
                    .collect();
                shares.sort();
                format!(
                    "{} {} {} total={} rest={} rows={rows:?} shares={shares:?}",
                    exposure.direction.as_str(),
                    exposure.method.as_str(),
                    asset(&exposure.asset),
                    exposure.total,
                    exposure.unattributed
                )
            })
            .collect(),
    );
}

fn tainted(out: &mut String, found: &TaintGraph) {
    assert!(found.peers().is_empty());
    graph(out, &found.near().graph);
    if let Some(forward) = found.forward() {
        trace(out, "forward", forward);
    }
    if let Some(backward) = found.backward() {
        trace(out, "backward", backward.trace());
        section(
            out,
            "origins",
            backward
                .origins()
                .iter()
                .map(|origin| {
                    format!(
                        "{} {} {} upstream={}",
                        place(origin.address()),
                        asset(origin.asset()),
                        origin.amount(),
                        origin.upstream()
                    )
                })
                .collect(),
        );
        section(
            out,
            "received",
            backward
                .received()
                .iter()
                .map(|(got, amount)| format!("{} {amount}", asset(got)))
                .collect(),
        );
        let _ = writeln!(out, "considered {}", backward.considered());
    }
    exposures(out, "exposures", found.exposures());
    exposures(out, "compared", found.compared());
    section(out, "sinks", found.sinks().iter().map(place).collect());
    section(
        out,
        "unopened",
        found
            .unopened()
            .iter()
            .map(|(address, held)| format!("{} {}", place(address), asset(held)))
            .collect(),
    );
    let _ = writeln!(out, "gapped {}", found.gapped());
}

fn stored(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/reference")
        .join(format!("{name}.txt"))
}

fn shortened(text: &str) -> String {
    let mut text = text.to_owned();
    for byte in 0..=u8::MAX {
        text = text.replace(&account(byte).to_string(), &format!("@{byte:02x}"));
    }
    text.replace(&format!("0x{}", "0".repeat(60)), "#")
}

fn check(name: &str, found: &str) {
    let found = &shortened(found);
    let path = stored(name);
    if std::env::var_os("LEDGERSCOPE_WRITE_REFERENCE").is_some() {
        fs::write(&path, found).unwrap();
        return;
    }
    let expected = fs::read_to_string(&path).unwrap();
    if expected == *found {
        return;
    }
    let difference = expected
        .lines()
        .zip(found.lines())
        .enumerate()
        .find(|(_, (left, right))| left != right);
    panic!("{name} left its reference, first difference: {difference:#?}");
}

async fn graphs(family: Family, name: &str) {
    let explorer = explorer(family);
    let mut out = String::new();
    for (title, request) in [
        ("roots", rooted(2)),
        ("blocks", ExploreRequest::blocks(vec![span()], true)),
    ] {
        let _ = writeln!(out, "# {title}");
        let found = unfold(explorer.explore(request).await.unwrap());
        assert!(!found.edges().is_empty());
        graph(&mut out, &found);
    }
    check(name, &out);
}

async fn traces(family: Family, name: &str) {
    let explorer = explorer(family);
    let mut out = String::new();
    for method in TaintMethod::ALL {
        let _ = writeln!(out, "# {}", method.as_str());
        let request = TraceRequest {
            policy: TaintPolicy {
                method,
                ..TaintPolicy::default()
            },
            stops: vec![account(9)],
            wrapped_native: Some(account(WRAPPED)),
            direction: TraceDirection::Both,
            compare: method == TaintMethod::Haircut,
            ..TraceRequest::default()
        };
        let found = unfold(
            explorer
                .trace(
                    rooted(2),
                    request,
                    &LabelMarker::new(Arc::new(Labels)),
                    None,
                )
                .await
                .unwrap(),
        );
        assert!(!found.exposures().is_empty());
        tainted(&mut out, &found);
    }
    check(name, &out);
}

#[tokio::test]
async fn evm_graphs_stay_as_they_were() {
    graphs(Family::Evm, "evm_graph").await;
}

#[tokio::test]
async fn tron_graphs_stay_as_they_were() {
    graphs(Family::Tron, "tron_graph").await;
}

#[tokio::test]
async fn evm_traces_stay_as_they_were() {
    traces(Family::Evm, "evm_trace").await;
}

#[tokio::test]
async fn tron_traces_stay_as_they_were() {
    traces(Family::Tron, "tron_trace").await;
}
