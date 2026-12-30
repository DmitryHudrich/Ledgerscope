# Ledgerscope

EVM and Tron transaction analysis: address graph, labels and actor classification, plus a passive TLS observer.

![Entity view: registry entities, their wallets and money flows on a Tron investigation canvas](docs/images/entity-view.png)

## External APIs

Everything Ledgerscope talks to outside your own machine. All calls are made by `web-api`; the browser only calls `web-api`, and the explorer links open when you click them. Answers are treated as untrusted input. Outgoing requests go through `PROXY` when it is set.

"Sends" is what the other side learns: anyone running one of these services can see which addresses, transactions or blocks you are looking at.

### Blockchain nodes

| Service | Used for | Calls | Sends | Key and limits |
|---|---|---|---|---|
| Ethereum and L2 RPC nodes: public ones from Chainlist, built-in `ethereum-rpc.publicnode.com`, `eth.drpc.org`, `eth.llamarpc.com`, `1rpc.io` and testnet nodes, plus your own | Blocks, transactions and logs, contract kind, token names, pool checks, raw data archive | `eth_getBlockByNumber`, `eth_getBlockReceipts`, `eth_blockNumber`, `eth_chainId`, `eth_call`, `eth_getCode`, `eth_getTransactionReceipt`; the node survey also tries `eth_getLogs`, `eth_getBalance`. Only with `RPC_DEBUG_CALLS=true` (off by default): `debug_traceTransaction` for inner ETH transfers, `debug_traceBlockByNumber` for the archive, `debug_traceCall` and `trace_call` in the survey | Block numbers, contract addresses, transaction hashes | No key for public nodes. `rpc.rps` (15 per second per node), nodes that fail or limit are slowed down and rotated |
| Tron HTTP nodes: `api.trongrid.io`, `tron-rpc.publicnode.com`, `tron.publicnode.com`, `tron.api.pocket.network`, `api.tronstack.io`; testnets on `nile.trongrid.io` and `api.shasta.trongrid.io`; plus Chainlist and your own | The same for Tron, inner TRX transfers, TRC-10 names | `wallet/getblock`, `getblockbynum`, `gettransactioninfobyblocknum`, `gettransactioninfobyid`, `triggerconstantcontract`, `getcontract`, `getassetissuebyid` | Block numbers, contract addresses, transaction hashes | Optional `TRONGRID_RPC_API_KEY` (falls back to `TRONGRID_API_KEY`), sent only to the TronGrid host. Same `rpc.rps` |
| [Chainlist](https://chainlist.org/rpcs.json) | List of networks and their public nodes | One GET of `rpcs.json`, kept in `cache/chainlist.json` | Nothing | No key. Off with `RPC_CHAINLIST=false` |
| [AWS public blockchain data](https://registry.opendata.aws/aws-public-blockchain/) | Bulk history of Ethereum mainnet instead of thousands of RPC calls | S3 listing and ranged downloads of daily parquet files: transactions, logs, blocks, traces | Dates | No key. Needs the `aws-public` cargo feature; off with `AWS_PUBLIC=false`. Files stay in `cache/aws-public` for `keep_days` |

Inner transfers of the native coin: logs do not say who a contract sent ETH or TRX to, so these transfers are read from a source that knows, once per transaction, and stored in the ClickHouse table `native_moves` with the name of that source. On Tron they come as `internal_transactions` in the transaction info. On EVM chains the sources are asked in this order: the transaction's own EIP-7708 logs, what is already stored, AWS traces kept in `raw_traces`, the node (`debug_traceTransaction`, only with `RPC_DEBUG_CALLS=true`), Etherscan (needs `ETHERSCAN_API_KEY`, at most `ETHERSCAN_RPS` requests a second, 3 by default). AWS keeps amounts as doubles, so a transaction with an inner transfer above 2^53 wei is not taken from there: the next source is asked, and without one its inner transfers stay unknown. Every successful contract call is asked about, except plain token transfers and approvals. `GRAPH_INNER_TRANSFERS=false` limits this to swaps that unwrap WETH or WTRX, carry a native amount or go through a pool of the native coin; graphs then build faster but miss other inner transfers. Nodes that leave this data out are skipped: a Tron node is checked once with a transaction known to have inner calls. On Tron they are stored while blocks load, from `gettransactioninfobyblocknum`, and what is still missing is asked for by whole blocks, one request per block instead of one per transaction. Nodes that have this data are kept for it: other requests go to them only when the rest are busy. Of the public nodes only TronGrid and Tatum were seen to give it, and Tatum allows 5 requests a minute without a key. If none has it, nothing is guessed: the swap stays unfolded and the number of such transactions is shown in the graph statistics. After five failures in a row a source is not asked again for a minute, the others go on.

### Address activity

| Service | Used for | Calls | Sends | Key and limits |
|---|---|---|---|---|
| [TronGrid](https://developers.tron.network/) | When a Tron address was active, to pick a block range | `v1/accounts/{address}/transactions`, `.../transactions/trc20`, `wallet/getblock` | The address | Works without a key, `TRONGRID_API_KEY` raises the limits |
| [Etherscan API v2](https://docs.etherscan.io/) | The same for EVM chains, inner transfers of a transaction | `api.etherscan.io/v2/api`: `txlist`, `txlistinternal`, `tokentx`, `getblocknobytime` | The address or the transaction hash | `ETHERSCAN_API_KEY` is required, without it the feature is off for EVM |

Both are off with `SCREENER_ENABLED=false` and read at most `SCREENER_MAX_EVENTS` events.

### Labels

| Service | Used for | Calls | Sends | Key and limits |
|---|---|---|---|---|
| [Tronscan](https://docs.tronscan.org/) | Public names and warnings of Tron addresses | `apilist.tronscanapi.com`: `api/account/tag`, then `api/contract` if the first gave no name | The address | `TRONSCAN_API_KEY` is required, `TRONSCAN_RPS` (2) |
| [CryptoLabel](https://cryptolabel.io/) | Names of Ethereum mainnet and Tron addresses | `cryptolabel.io/api/v1/address/{chain}/{address}` | The address | `CRYPTOLABEL_API_KEY` is required, `CRYPTOLABEL_RPS` (2) |

Addresses are asked about when you start label loading, or for the whole canvas if automatic loading is on. Answers are cached in `cache/labels`; when the way Tronscan answers are read changes, the cached Tron addresses are asked about again at startup. Every label keeps the name of its source.

### Prices and exchange rates

For display and reports only; tracing never uses them.

| Service | Used for | Calls | Sends | Key and limits |
|---|---|---|---|---|
| [DefiLlama](https://defillama.com/docs/api) | Token and coin prices in USD at transaction time | `coins.llama.fi/batchHistorical` | Token contracts and times | No key |
| [CoinGecko](https://docs.coingecko.com/) | Fills in what DefiLlama does not have, last 364 days | `api/v3/coins/.../market_chart/range` | Token contracts and time ranges | `COINGECKO_API_KEY` (demo key) is required, otherwise unused |
| [European Central Bank](https://data.ecb.europa.eu/help/api/overview) | Daily rates: USD, EUR, CHF, CNY and others | `data-api.ecb.europa.eu/service/data/EXR` | Currency and dates | No key |
| [Bank of Russia](https://www.cbr.ru/development/SXML/) | Daily rates: RUB, KZT, UAH, AED and others | `cbr.ru/scripts/XML_dynamic.asp` | Currency and dates | No key |

Prices and rates are stored in ClickHouse and not asked for twice. Everything here is off with `PRICES_ENABLED=false`.

### Links only

Etherscan and its sister explorers, Snowtrace, Tronscan and Arkham are opened from the menus as ordinary links. No Arkham API is used.

## TODO: tracer (swaps, DEX, labels)

Context: analysis of a LedgerScope export (Ethereum, blocks 26306142–26323955). The export only contains ERC-20 transfers and failed calls, so swaps and protocols have to be reconstructed by us. The export is capped at 20,000 transactions (~55% of the range covered).

### 0. What LedgerScope already has

#### Loading and storage

- [x] RPC node pool: rotation, per-node limits, retries, call monitoring, user's own nodes
- [x] Blocks via batched `eth_getBlockByNumber` + `eth_getBlockReceipts` (10 blocks per batch)
- [x] Parallel windowed loading, batched writes to ClickHouse, indexed-block cache in Redis
- [x] AWS public blockchain dataset (S3, parquet): on-disk day cache, enabled via config and the `aws-public` cargo feature
- [x] Per-block source in the index (rpc / dataset), re-fetch via RPC for exact wei
- [x] Index coverage and histogram, confirmation before loading missing blocks
- [x] Progress: RPC and dataset scan (with file download in MB), graph build stages, stop loading
- [x] Multichain: EVM and L2s from chainlist, TRON
- [ ] AWS: download both daily files in parallel and ahead of time, parse each day once, parse parquet on separate threads

#### Graph

- [x] Graph from addresses with traversal depth
- [x] "All transactions in block range" mode
- [x] Multiple block ranges: each with its own source, stats (exact / approximate / not indexed) and a latest button
- [x] Autofill of already indexed ranges
- [x] Filters: transaction types, reverted, self-transfers, minimum amount, single asset, wallets / contracts, labels, minimum counterparties, minimum transactions per flow, maximum hops from root, tags
- [x] Timeline: block display window via slider and bound inputs
- [x] Wallet search on canvas: address, partial address, TRON base58, labels, tags
- [x] Selection with hotkeys: node with neighbors, grow and shrink, neighbors, connected component, invert
- [x] Groups, hiding nodes and transactions, focus and dimming, annotations
- [x] Transaction table, node and edge inspectors, PNG and JSON export
- [x] Edge types: transfer, swap, approval, contract call (method name when known), contract creation, Tron network operation (energy, bandwidth, staking); a failed transaction is a mark on any type; own filter and legend line for each
- [x] Exact swaps folded into nodes, with extra outputs, pool names and merging of one wallet's swaps
- [x] Path between chosen addresses inside the loaded graph
- [x] Entity view: addresses of one entity as a single node, transfers between entities
- [x] Fast rendering of large graphs

#### Labels and heuristics

- [x] Address labels: etherscan-json, user, team
- [x] Tag core: every tag has a source (heuristic / provider / user / agent), version, confidence, evidence transactions
- [x] Heuristics: TRON energy rental, gas top-up and gas sponsor, fan-in / fan-out, exchange deposit addresses, categories from label keywords (exchange, bridge, mixer, DEX, lending, sanctions)
- [x] IP ↔ wallet from TLS observations
- [x] Address label providers: Tronscan (Tron) and CryptoLabel (Ethereum mainnet, Tron)
- [x] Entities, clusters, attributions and identity claims with provenance; import and export of entities and labels with field mapping
- [x] Ethereum and Tron bridge addresses as built-in lists
- [x] MCP server: every documented API operation as a tool, except auth, API keys, public links, streams and TLS intake
- [ ] Store tags in Postgres (currently computed on the fly per request)
- [ ] More label providers: Arkham, open label sets
- [ ] MCP: `explain_address` and `propose_tag` as separate tools (partial: graph, tags, labels and claims are reachable through the generated API tools)
- [ ] Derived flow tags: "exchange inflow", "via bridge" (partial: bridge transfers are marked in the graph)

#### Accounts and canvases

- [x] Accounts, teams, roles
- [x] Saved canvases, sharing, public links
- [x] Snapshots and autosaves (last 20), open by canvas setting or a specific version
- [x] Start screen: last canvas, local session or account sign-in
- [x] Investigation reports: PDF, HTML, Markdown, CSV, JSON
- [x] Cases: status, priority, responsible person, due date and outcome; several canvases in one case with one-click switching and common addresses
- [x] Comments on a case, canvas, address or single transaction, with mentions, earlier texts and a "to check / resolved" mark
- [x] Append-only activity log per case, team and person; actions through an API key or an agent are marked
- [x] Case details, unresolved questions and the log in reports
- [x] Interface in English and Russian

### 1. Data (do this first)

- [ ] Native ETH via traces (`trace_block` / `debug_traceTransaction`) (partial: taken from AWS traces or Etherscan per transaction and shown as separate transfers, debug calls to nodes are off by default; the index does not find an address that only received inner transfers)
- [ ] Transaction metadata: gas, nonce, `logIndex` in the graph (partial: `tx.from`, `tx.to` and the input selector are used)
- [x] WETH `Deposit` / `Withdrawal` (wrap/unwrap) as its own edge type
- [x] Amounts in the currency each user picks, at transaction time: DefiLlama prices (CoinGecko as an optional second source), ECB and Bank of Russia rates; an estimate for display and reports, never used by tracing
- [x] Source: own Erigon/Reth, RPC provider or BigQuery `crypto_ethereum.logs` / `traces` (currently: pool of public and own RPCs + AWS public dataset)

### 2. Swap decoders

- [x] Address registry: contract → protocol, type, tokens, fee, factory (partial: Uniswap v2/v3/v4 and forks, verified on-chain via factory / PoolManager, persisted in ClickHouse)
- [ ] Normalized record: `{tx, logIndex, protocol, pool, trader, tokenIn, amountIn, tokenOut, amountOut}` (partial: exact swaps carry the payer, the recipient, both amounts and the pools; no `logIndex`)
- [x] Uniswap v2 + Sushi and forks (`Swap`, verify via `factory` / `getPair`)
- [x] Uniswap v3 (`Swap`, `factory.getPool`)
- [x] Uniswap v4 (PoolManager `0x000000000004444c5dc75cb358380d2e3de08a90`, `Swap`, pool by `id`, key read from the v4 PositionManager `poolKeys` and checked against the `id` hash)
- [x] SunSwap v4 (PoolManager `TVjuTE3V5bMVdpfNhid8kD2v35T2k1u1Br`, `Swap` with a protocol fee, key read from the manager's `poolIdToPoolKey` and checked against the `id` hash)
- [ ] Uniswap v4 pools unknown to the PositionManager (created directly or only touched by other routers): `poolKeys` returns nothing, so tokens and fee stay unknown and the pool is rechecked once a minute. `Initialize` logs are not an option on public RPCs (`eth_getLogs` ranges from the PoolManager deploy block are rejected, 1000 to 100000 blocks max); needs an archive or keyed RPC, our own index of `Initialize` events, or tokens inferred from the transfers in the swap tx. The PositionManager address (`0xbD216513d74C8cf14cf4747E6AaA6420FF64ee9e`) is not verified against a live node yet: a wrong address only leaves v4 pools unresolved
- [ ] Curve (`TokenExchange`, `TokenExchangeUnderlying`, MetaRegistry for coin indices)
- [ ] Balancer v2 (Vault, `Swap`, `poolId`)
- [ ] CoW Protocol (GPv2Settlement, `Trade`, trader = `owner`, not the solver)
- [ ] Aggregators (1inch etc.): router list by `tx.to` (partial: a route through verified pools becomes one swap when all transfers add up exactly)
- [ ] RFQ (Bebop, Hashflow, 0x RFQ, UniswapX): settlement contract events + "opposing transfers without a pool" heuristic
- [ ] Unknown pools whose factory is not known (partial: `token0()`, `token1()` and `factory()` are asked, only pools confirmed by a known factory are accepted)
- [ ] Cross-check against Dune `dex.trades`

### 3. Other protocols

- [ ] Bridges (Across, Stargate, LayerZero, Wormhole, native L2 bridges) (partial: Ethereum and Tron sides are matched by order number for LayerZero OFT, deBridge, Across, Symbiosis, Butter and Allbridge; L2 not yet)
- [ ] ERC-4337 (bundler ≠ user) and Safe multisigs
- [ ] EIP-7702: delegated EOAs break the simple EOA / contract split
- [ ] Lending / staking: Aave, Compound, Morpho, Lido (rebasing tokens, stETH)
- [ ] Permit2, NFTs (ERC-721/1155), flash loans (plain ERC-20 `approve` is done)
- [ ] Mixers (Tornado Cash etc.)

### 4. Entities and labels

- [ ] Address labels: CEX wallets, pools, routers, bridges, bots, sanctions lists (partial: Tronscan and CryptoLabel names, categories from label keywords, pool names, Tron bridges)
- [ ] Clustering: common gas source, deposit address reuse, synchronized activity (partial: manual clusters with merge and split, `gas.top_up` and `exchange.deposit_candidate` heuristics)
- [ ] Node classification: pool / router / user / bot / transit contract

### 5. Reliability

- [ ] Spam token and address poisoning filter
- [ ] Pagination of large graphs (partial: the answer says when it was cut; the limit is `GRAPH_MAX_EDGES`, 20,000 by default)
- [ ] Reorgs, dedup by `(tx, logIndex)`, incremental indexing and cache (partial: incremental indexing, cache and transaction dedup in ClickHouse exist, reorgs do not)

### 6. Analysis and graph

- [x] Taint analysis, haircut: forward, backward and both, through swaps and wrapping
- [ ] Taint analysis, FIFO
- [ ] Collapse transit nodes (hide pools and routers, show trader → trader flow) (partial: done for exact swaps)
- [ ] Path finding beyond the loaded graph and by time window (partial: path inside the loaded graph)
- [ ] Multichain: same address on L2s

### 7. Investigation: CEX theft, Nov 1 ($106M+, USDC/USDT)

Source: community alert. Funds were withdrawn from several CEX accounts as USDC/USDT, swapped USDC → ETH, sent to instant exchanges (WellWallet, Kyrrex, …), converted to XMR via Wagyu and bridged to other chains. The actor is unidentified; the alert's author says with high confidence it is not Lazarus.

Theft addresses (seeds):

```
0xADd95cD98E0288ba69785E3151E1db86adF8Dd58
0x29e9D7715D935e0D0D4B0DD0efC952A97E551020
0x378B4f150707C283574DC89739608D29036D57d5
0x795a9d22F233024487161Fe6daFf73397c162621
0x730Bcb1296758c377149d7409f98f041cf723992
0x12D9012731eb0D54871A31Af5566Eb9ECCa351Db
0x5A154f77852ed274Fd6F4c324a1Ee27809052FF7
0xA1096A66f9ed58A9594A6A1ad67A5472C0907224
0x90F0b6D51ed2FE2348A45b2C49BC441E959bc557
0x8A97BC406180e28b11C5495fA099BF5119c6C6B0
0xd010cba790a6ab0048da18f2fbe8e3faf463a16a
```

Constraint: few public nodes serve `trace_*` / `debug_trace*`. Inner ETH is taken from AWS traces and Etherscan, and with `RPC_DEBUG_CALLS=true` from `debug_traceTransaction` (none of it checked on live Ethereum yet); otherwise it has to be recovered from logs, calldata and balances.

#### Already in the TODO above, now blocking this case

- [ ] §1 WETH `Deposit` / `Withdrawal` as graph edges (the tracer already reads them)
- [ ] §1 Transaction metadata: `logIndex` and calldata decoding
- [ ] §2 Aggregators (1inch, 0x, Paraswap) and CoW (`Trade`, trader = `owner`): USDC → ETH swaps of this size rarely go through a single pool
- [ ] §3 Bridges: Across, Stargate, CCTP, native L2 bridges
- [ ] §4 Labels for CEX hot wallets and bridges
- [x] §6 Taint analysis (haircut)
- [ ] §6 Collapse transit nodes (partial: exact swaps)
- [ ] §6 Multichain: same address on L2s
- [ ] §6 Path finding beyond the loaded graph

#### New for this case

- [ ] Native ETH without traces (partial: the router payout with its `eth_payout_from_logs` source works in the tracer; calldata and balance checks do not exist):
  - an EOA's outgoing ETH is always a top-level tx and already visible; only incoming internal ETH is lost
  - router payout: WETH `Withdrawal(src = router)` plus a swap in the same tx → ETH edge router → recipient
  - recipient from calldata: UniversalRouter `UNWRAP_WETH` / `SWEEP` / `PAY_PORTION`, V2/V3 router `unwrapWETH9(recipient)`, 1inch `unoswap*`; `MSG_SENDER` (`address(1)`) resolves to `tx.from`; fallback is `tx.from` with lower confidence
  - edge source `heuristic("eth_payout_from_logs", 1)` with the swap tx as evidence
  - verification: `eth_getBalance(addr, n-1)` vs `eth_getBalance(addr, n)` for blocks where a seed or traced address appears, compared with the visible in/out minus gas; a mismatch flags an unexplained internal transfer (needs an archive node)
- [ ] Case import: key `incident.theft` and a link to the alert for a whole seed list (partial: address lists can be pasted as roots, labels and entities can be imported in bulk)
- [ ] Follow-the-money traversal: mark exits by kind (CEX, instant exchange, XMR swap, bridge) (partial: tracing goes in time order, through swaps, and stops at chosen addresses)
- [ ] Label set for instant exchanges and XMR swap services (WellWallet, Kyrrex, Wagyu, FixedFloat, ChangeNOW, SideShift, eXch, …) with `provider` provenance; keys `entity.instant_exchange`, `entity.xmr_swap`
- [ ] Cross-chain edges from bridge logs: Across `FundsDeposited` (`destinationChainId`, `recipient`), CCTP `DepositForBurn` (`destinationDomain`, `mintRecipient`); edge to the same or another address on the destination chain (partial: done between Ethereum and Tron, other networks are only named)
- [ ] One request across several EVM chains for the same seed list
- [ ] Window per address from its first incoming transfer instead of one global range (partial: the block limit is optional, the screener suggests ranges by address activity)
- [ ] Watch seeds and traced addresses for new activity (the actor is still moving funds)
- [ ] USDT `AddedBlackList` / USDC `Blacklisted` events: show which balances are already frozen
- [x] Case report export: addresses, evidence txs, amounts, tag provenance

### Notes on the analyzed graph

- Main node `0xd661623947ef2ead12d577b47021c167d163b0c5`: EOA, ~19,000 transfers in 33 hours, ~$72M turnover in WETH/USDC. Looks like a market maker or arbitrageur; no labels in the export.
- `0x2192bc3b4028acc1113f2cd9ac2cba70c36520db`: intermediary contract, USDC and WETH pass through it at near-zero balance; 413 failed calls from `0x7405…` and `0x0927…`, reason unclear.
