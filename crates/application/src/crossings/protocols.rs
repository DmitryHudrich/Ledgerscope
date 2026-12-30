use alloy_primitives::{Address, B256, U256, address, b256, keccak256};

use domain::{
    chain::{ETHEREUM, TRON_MAINNET as TRON},
    eth::{EthAddress, EthLog, MinedTx},
};

use super::{Crossing, Hunt, Side, evm, network, traced, window};

const OFT: &str = "layerzero_oft";
const DLN: &str = "debridge_dln";
const ACROSS: &str = "across";
const SYMBIOSIS: &str = "symbiosis";
const BUTTER: &str = "butter";
const ALLBRIDGE: &str = "allbridge_core";
const THORCHAIN: &str = "thorchain";

const HOUR: u64 = 3_600;
const USUAL_SECS: u64 = 6 * HOUR;
const BUTTER_SECS: u64 = 24 * HOUR;

const OFT_SENT: B256 = b256!("0x85496b760a4b7f8d66384b9df21b381f5d1b1e79f229a47aaf4c232edc2fe59a");
const OFT_RECEIVED: B256 =
    b256!("0xefed6d3500546b29533b128a29e3a94d70788727f0507505ac12eaf2e578fd9c");
const PACKET_SENT: B256 =
    b256!("0x1ab700d4ced0c005b164c0f789fd09fcbb0156d4c2041b8a3bfbcd961cd1567f");
const PACKET_DELIVERED: B256 =
    b256!("0x3cd5e48f9730b129dc7550f0fcea9c767b7be37837cd10e55eb35f734f4bca04");
const DLN_CREATED: B256 =
    b256!("0xfc8703fd57380f9dd234a89dce51333782d49c5902f307b02f03e014d18fe471");
const DLN_FULFILLED: B256 =
    b256!("0xd281ee92bab1446041582480d2c0a9dc91f855386bb27ea295faac1e992f7fe4");
const DLN_FULFILLED_EXACT: B256 =
    b256!("0xc164aca37b9805a1c9027b6f32260a069723a82926f6e9ece4926e4dd3ea8ecf");
const ACROSS_DEPOSITED: B256 =
    b256!("0x32ed1a409ef04c7b0227189c3a103dc5ac10e775a15b785dcc510201f7c25ad3");
const ACROSS_FILLED: B256 =
    b256!("0x44b559f101f8fbcc8a0ea43fa91a05a729a5ea6e14a7c75aa750374690137208");
const SYMBIOSIS_SENT: B256 =
    b256!("0x31325fe0a1a2e6a5b1e41572156ba5b4e94f0fae7e7f63ec21e9b5ce1e4b3eab");
const SYMBIOSIS_ROUTE: B256 =
    b256!("0x532dbb6d061eee97ab4370060f60ede10b3dc361cc1214c07ae5e34dd86e6aaf");
const SYMBIOSIS_RECEIVED: B256 =
    b256!("0xaeef64b7687b985665b6620c7fa271b6f051a3fbe2bfc366fb9c964602eb6d26");
const BUTTER_OUT: B256 =
    b256!("0x469059a9fd182ad3741bdd67b925e15056d35262609ea83393db7e8fb5a05ab1");
const BUTTER_IN: B256 = b256!("0x13d3a5b2d6aaada5c31b5654f99c2ab9587cf9a53ee4b2e25b6c68a8dfaa4472");
const ALLBRIDGE_SENT: B256 =
    b256!("0x9cd6008e8d4ebd34fd9d022278fec7f95d133780ecc1a0dea459fae3e9675390");
const ALLBRIDGE_RECEIVED: B256 =
    b256!("0xe9d840d27ab4032a839c20760fb995af8e3ad1980b9428980ca1c7e072acd87a");
const ALLBRIDGE_MESSAGE_SENT: B256 =
    b256!("0x54791b38f3859327992a1ca0590ad3c0f08feba98d1a4f56ab0dca74d203392a");
const ALLBRIDGE_MESSAGE_RECEIVED: B256 =
    b256!("0xe29dc34207c78fc0f6048a32f159139c33339c6d6df8b07dcd33f6d699ff2327");
const ALLBRIDGE_SWAPPED: B256 =
    b256!("0xa930da1d3f27a25892307dd59cec52dd9b881661a0f20364757f83a0da2f6873");
const THORCHAIN_DEPOSIT: B256 =
    b256!("0xef519b7eb82aaf6ac376a6df2d793843ebfd593de5f1a0601d3cc6ab49ebb395");

const META_MINT: [u8; 4] = [0xc2, 0x9a, 0x91, 0xbc];
const META_BURN: [u8; 4] = [0xe6, 0x6b, 0xb5, 0x50];

const EVM_ENDPOINT: Address = address!("0x1a44076050125825900e736c501f859c50fe728c");
const TRON_ENDPOINT: Address = address!("0x0af59750d5db5460e5d89e268c474d5f7407c061");
const EVM_DLN_SOURCE: Address = address!("0xef4fb24ad0916217251f553c0596f8edc630eb66");
const EVM_DLN_DESTINATION: Address = address!("0xe7351fd770a37282b91d153ee690b63579d6dd7f");
const TRON_DLN_SOURCE: Address = address!("0xe6f924e3c42350684af70f798c3ca2533a4c5bd0");
const TRON_DLN_DESTINATION: Address = address!("0xe8e2948b1e24e05c017aca0dce44630595c464eb");
const ETHEREUM_SPOKE: Address = address!("0x5c7bcd6e7de5423a257d81b442095a1a6ced35c5");
const TRON_SPOKE: Address = address!("0xc148af9b50bc03cc0c616cd85c66aae9bd90cd80");
const ETHEREUM_PORTAL: Address = address!("0xb8f275fbf7a959f4bce59999a2ef122a099e81a8");
const TRON_PORTALS: &[Address] = &[
    address!("0x21fb7f70b95d119f7594267a79e2897290a21caf"),
    address!("0x8dcff64de604f7543465981363e9f73b4af16504"),
    address!("0xd83b5752b42856a08087748de6095af0be52d299"),
];
const ETHEREUM_BUTTER: Address = address!("0x0000317bec33af037b5fab2028f52d14658f6a56");
const TRON_BUTTER: Address = address!("0xf030b8253704c2230c2cf4fb5523b410f66ff75c");
const ETHEREUM_ALLBRIDGE: Address = address!("0x609c690e8f7d68a59885c9132e812eebdaaf0c9e");
const TRON_ALLBRIDGE: Address = address!("0x0a38028ed6146aa29c687c052b233131468b6635");
const ETHEREUM_MESSENGER: Address = address!("0x203e8785b4d4312c4152d0c42ba3fa8bd79086da");
const TRON_MESSENGER: Address = address!("0x692687336b8beb04682048ca402e7adfcf140f98");
const ETHEREUM_THORCHAIN: Address = address!("0xd37bbe5744d730a1d98d8dc97c42f0ca46ad7146");

type Reader = fn(&Scene<'_>, &EthLog) -> Option<Crossing>;

struct Event {
    topic: B256,
    read: Reader,
}

const EVENTS: &[Event] = &[
    Event {
        topic: OFT_SENT,
        read: oft_sent,
    },
    Event {
        topic: OFT_RECEIVED,
        read: oft_received,
    },
    Event {
        topic: DLN_CREATED,
        read: dln_created,
    },
    Event {
        topic: DLN_FULFILLED,
        read: dln_fulfilled,
    },
    Event {
        topic: DLN_FULFILLED_EXACT,
        read: dln_fulfilled,
    },
    Event {
        topic: ACROSS_DEPOSITED,
        read: across_deposited,
    },
    Event {
        topic: ACROSS_FILLED,
        read: across_filled,
    },
    Event {
        topic: SYMBIOSIS_SENT,
        read: symbiosis_sent,
    },
    Event {
        topic: SYMBIOSIS_RECEIVED,
        read: symbiosis_received,
    },
    Event {
        topic: BUTTER_OUT,
        read: butter_out,
    },
    Event {
        topic: BUTTER_IN,
        read: butter_in,
    },
    Event {
        topic: ALLBRIDGE_SENT,
        read: allbridge_sent,
    },
    Event {
        topic: ALLBRIDGE_RECEIVED,
        read: allbridge_received,
    },
    Event {
        topic: THORCHAIN_DEPOSIT,
        read: thorchain_deposit,
    },
];

struct Scene<'a> {
    chain: u64,
    mined: &'a MinedTx,
}

impl<'a> Scene<'a> {
    fn logs(&self) -> &'a [EthLog] {
        self.mined.receipt().logs()
    }

    fn from(&self, contracts: &[Address], topic: B256) -> impl Iterator<Item = &'a EthLog> {
        self.logs()
            .iter()
            .filter(move |log| log.topics().first() == Some(&topic) && by(log, contracts))
    }
}

pub fn title(protocol: &str) -> &'static str {
    match protocol {
        OFT => "LayerZero OFT",
        DLN => "deBridge DLN",
        ACROSS => "Across",
        SYMBIOSIS => "Symbiosis",
        BUTTER => "Butter Network",
        ALLBRIDGE => "Allbridge Core",
        THORCHAIN => "THORChain",
        _ => "bridge",
    }
}

pub fn read(chain: u64, mined: &MinedTx) -> Vec<Crossing> {
    if !mined.receipt().succeeded() {
        return Vec::new();
    }
    let scene = Scene { chain, mined };
    let mut found: Vec<Crossing> = Vec::new();
    for log in scene.logs() {
        let Some(topic) = log.topics().first() else {
            continue;
        };
        let Some(event) = EVENTS.iter().find(|event| event.topic == *topic) else {
            continue;
        };
        if let Some(crossing) = (event.read)(&scene, log) {
            let twin = found
                .iter()
                .any(|known| known.order() == crossing.order() && known.side == crossing.side);
            if !twin {
                found.push(crossing);
            }
        }
    }
    found
}

pub fn hunt(crossing: &Crossing, near: u64, far: u64, at: u64) -> Option<Hunt> {
    let side = crossing.side.other();
    let id = Some(crossing.id);
    let departure = side == Side::Departure;
    let mut longest = USUAL_SECS;
    let (contracts, events, topics, word): (Vec<Address>, _, _, _) = match crossing.protocol {
        OFT => (
            vec![Address::from(**crossing.far_contract?.address())],
            vec![if departure { OFT_SENT } else { OFT_RECEIVED }],
            [id, None, None],
            None,
        ),
        DLN => (
            dln_contracts(far, side).to_vec(),
            if departure {
                vec![DLN_CREATED]
            } else {
                vec![DLN_FULFILLED, DLN_FULFILLED_EXACT]
            },
            [None; 3],
            Some((1, crossing.id)),
        ),
        ACROSS => (
            spokes(far).to_vec(),
            vec![if departure {
                ACROSS_DEPOSITED
            } else {
                ACROSS_FILLED
            }],
            [
                Some(B256::from(U256::from(near))),
                Some(crossing.nonce?),
                None,
            ],
            None,
        ),
        SYMBIOSIS if departure => (
            portals(far).to_vec(),
            vec![SYMBIOSIS_SENT],
            [None; 3],
            Some((0, crossing.id)),
        ),
        SYMBIOSIS => (
            portals(far).to_vec(),
            vec![SYMBIOSIS_RECEIVED],
            [None, id, None],
            None,
        ),
        BUTTER => {
            longest = BUTTER_SECS;
            (
                butters(far).to_vec(),
                vec![if departure { BUTTER_OUT } else { BUTTER_IN }],
                [id, None, None],
                None,
            )
        }
        ALLBRIDGE => (
            messengers(far).to_vec(),
            vec![if departure {
                ALLBRIDGE_MESSAGE_SENT
            } else {
                ALLBRIDGE_MESSAGE_RECEIVED
            }],
            [id, None, None],
            None,
        ),
        _ => return None,
    };
    if contracts.is_empty() || !traced(far) {
        return None;
    }
    let (from, to) = window(side, at, longest);
    Some(Hunt {
        side,
        contracts: contracts.into_iter().map(EthAddress::from).collect(),
        events,
        topics,
        word,
        from,
        to,
    })
}

fn endpoints(chain: u64) -> &'static [Address] {
    match chain {
        TRON => &[TRON_ENDPOINT],
        chain if evm(chain) => &[EVM_ENDPOINT],
        _ => &[],
    }
}

fn dln_contracts(chain: u64, side: Side) -> &'static [Address] {
    match (chain, side) {
        (TRON, Side::Departure) => &[TRON_DLN_SOURCE],
        (TRON, Side::Arrival) => &[TRON_DLN_DESTINATION],
        (chain, Side::Departure) if evm(chain) => &[EVM_DLN_SOURCE],
        (chain, Side::Arrival) if evm(chain) => &[EVM_DLN_DESTINATION],
        _ => &[],
    }
}

fn spokes(chain: u64) -> &'static [Address] {
    match chain {
        ETHEREUM => &[ETHEREUM_SPOKE],
        TRON => &[TRON_SPOKE],
        _ => &[],
    }
}

fn portals(chain: u64) -> &'static [Address] {
    match chain {
        ETHEREUM => &[ETHEREUM_PORTAL],
        TRON => TRON_PORTALS,
        _ => &[],
    }
}

fn butters(chain: u64) -> &'static [Address] {
    match chain {
        ETHEREUM => &[ETHEREUM_BUTTER],
        TRON => &[TRON_BUTTER],
        _ => &[],
    }
}

fn allbridges(chain: u64) -> &'static [Address] {
    match chain {
        ETHEREUM => &[ETHEREUM_ALLBRIDGE],
        TRON => &[TRON_ALLBRIDGE],
        _ => &[],
    }
}

fn messengers(chain: u64) -> &'static [Address] {
    match chain {
        ETHEREUM => &[ETHEREUM_MESSENGER],
        TRON => &[TRON_MESSENGER],
        _ => &[],
    }
}

fn thorchains(chain: u64) -> &'static [Address] {
    match chain {
        ETHEREUM => &[ETHEREUM_THORCHAIN],
        _ => &[],
    }
}

fn by(log: &EthLog, contracts: &[Address]) -> bool {
    contracts
        .iter()
        .any(|known| known.as_slice() == log.address().address().as_slice())
}

fn word(data: &[u8], index: usize) -> Option<B256> {
    let start = index.checked_mul(32)?;
    slice(data, start, 32).map(B256::from_slice)
}

fn slice(data: &[u8], start: usize, length: usize) -> Option<&[u8]> {
    data.get(start..start.checked_add(length)?)
}

fn number(data: &[u8], index: usize) -> Option<U256> {
    word(data, index).map(|word| U256::from_be_bytes(word.0))
}

fn small(data: &[u8], index: usize) -> Option<usize> {
    number(data, index)?.try_into().ok()
}

fn holder(data: &[u8], index: usize) -> Option<EthAddress> {
    word(data, index).map(EthAddress::from_word)
}

fn nested(data: &[u8], index: usize) -> Option<&[u8]> {
    data.get(small(data, index)?..)
}

fn blob(data: &[u8], index: usize) -> Option<&[u8]> {
    let tail = nested(data, index)?;
    slice(tail, 32, small(tail, 0)?)
}

fn padded(raw: &[u8]) -> Option<B256> {
    (raw.len() <= 32 && !raw.is_empty()).then(|| B256::left_padding_from(raw))
}

fn guid(nonce: &[u8], source: &[u8], sender: &[u8], destination: &[u8], receiver: &[u8]) -> B256 {
    keccak256([nonce, source, sender, destination, receiver].concat())
}

fn oft_sent(scene: &Scene<'_>, log: &EthLog) -> Option<Crossing> {
    let [_, id, from] = log.topics() else {
        return None;
    };
    let data = log.data();
    let packet = scene
        .from(endpoints(scene.chain), PACKET_SENT)
        .filter_map(|sent| blob(sent.data(), 0))
        .find(|packet| slice(packet, 81, 32) == Some(id.as_slice()))?;
    let sender = slice(packet, 13, 32)?;
    let receiver = slice(packet, 49, 32)?;
    let proven = guid(
        slice(packet, 1, 8)?,
        slice(packet, 9, 4)?,
        sender,
        slice(packet, 45, 4)?,
        receiver,
    );
    if proven != *id || EthAddress::from_word(B256::from_slice(sender)) != *log.address() {
        return None;
    }
    let peer = network(OFT, &small(data, 0)?.to_string());
    let mut crossing = Crossing::new(OFT, *id, Side::Departure, *log.address());
    crossing.party = Some(EthAddress::from_word(*from));
    crossing.recipient = oft_recipient(packet.get(113..)?).map(|raw| peer.show(&raw));
    crossing.sent = Some(number(data, 1)?);
    crossing.amount = Some(number(data, 2)?);
    crossing.far_contract = Some(EthAddress::from_word(B256::from_slice(receiver)));
    crossing.network = Some(peer);
    Some(crossing)
}

fn oft_recipient(message: &[u8]) -> Option<B256> {
    let body = match message.strip_prefix(&[0, 2]) {
        Some(body) if body.len() == 40 => body,
        _ => message,
    };
    slice(body, 0, 32).map(B256::from_slice)
}

fn oft_received(scene: &Scene<'_>, log: &EthLog) -> Option<Crossing> {
    let [_, id, to] = log.topics() else {
        return None;
    };
    let data = log.data();
    let source = word(data, 0)?;
    let here = own_number(OFT, scene.chain)?.to_be_bytes();
    let receiver = B256::left_padding_from(log.address().address().as_slice());
    let sender = scene
        .from(endpoints(scene.chain), PACKET_DELIVERED)
        .filter(|delivered| holder(delivered.data(), 3) == Some(*log.address()))
        .find_map(|delivered| {
            let data = delivered.data();
            let sender = word(data, 1)?;
            let nonce = word(data, 2)?;
            let proven = guid(
                &nonce[24..],
                &source[28..],
                sender.as_slice(),
                &here,
                receiver.as_slice(),
            );
            (word(data, 0)? == source && proven == *id).then_some(sender)
        })?;
    let mut crossing = Crossing::new(OFT, *id, Side::Arrival, *log.address());
    crossing.network = Some(network(OFT, &small(data, 0)?.to_string()));
    crossing.party = Some(EthAddress::from_word(*to));
    crossing.amount = Some(number(data, 1)?);
    crossing.far_contract = Some(EthAddress::from_word(sender));
    Some(crossing)
}

fn own_number(protocol: &str, chain: u64) -> Option<u32> {
    super::LISTINGS
        .iter()
        .filter(|listing| listing.protocol == protocol)
        .flat_map(|listing| &listing.networks)
        .find(|(_, _, known)| *known == Some(chain))
        .and_then(|(number, _, _)| number.parse().ok())
}

fn dln_created(scene: &Scene<'_>, log: &EthLog) -> Option<Crossing> {
    if !by(log, dln_contracts(scene.chain, Side::Departure)) {
        return None;
    }
    let data = log.data();
    let order = nested(data, 0)?;
    let peer = network(DLN, &number(order, 5)?.to_string());
    let mut crossing = Crossing::new(DLN, word(data, 1)?, Side::Departure, *log.address());
    crossing.token = blob(order, 3)
        .filter(|raw| raw.len() == 20)
        .and_then(padded)
        .map(EthAddress::from_word);
    crossing.sent = Some(number(order, 4)?);
    crossing.amount = Some(number(order, 7)?);
    crossing.recipient = blob(order, 8).and_then(padded).map(|raw| peer.show(&raw));
    crossing.network = Some(peer);
    Some(crossing)
}

fn dln_fulfilled(scene: &Scene<'_>, log: &EthLog) -> Option<Crossing> {
    if !by(log, dln_contracts(scene.chain, Side::Arrival)) {
        return None;
    }
    let data = log.data();
    let order = nested(data, 0)?;
    let mut crossing = Crossing::new(DLN, word(data, 1)?, Side::Arrival, *log.address());
    crossing.network = Some(network(DLN, &number(order, 2)?.to_string()));
    crossing.amount = Some(if log.topics().first() == Some(&DLN_FULFILLED_EXACT) {
        number(data, 2)?
    } else {
        number(order, 7)?
    });
    crossing.token = blob(order, 6)
        .filter(|raw| raw.len() == 20)
        .and_then(padded)
        .map(EthAddress::from_word);
    crossing.party = blob(order, 8)
        .filter(|raw| raw.len() == 20)
        .and_then(padded)
        .map(EthAddress::from_word);
    Some(crossing)
}

fn across_order(origin: U256, deposit: &B256) -> B256 {
    keccak256([origin.to_be_bytes::<32>(), deposit.0].concat())
}

fn across_deposited(scene: &Scene<'_>, log: &EthLog) -> Option<Crossing> {
    let [_, destination, deposit, depositor] = log.topics() else {
        return None;
    };
    if !by(log, spokes(scene.chain)) {
        return None;
    }
    let data = log.data();
    let peer = network(ACROSS, &U256::from_be_bytes(destination.0).to_string());
    let id = across_order(U256::from(scene.chain), deposit);
    let mut crossing = Crossing::new(ACROSS, id, Side::Departure, *log.address());
    crossing.nonce = Some(*deposit);
    crossing.party = Some(EthAddress::from_word(*depositor));
    crossing.token = holder(data, 0);
    crossing.sent = Some(number(data, 2)?);
    crossing.amount = Some(number(data, 3)?);
    crossing.recipient = word(data, 7).map(|raw| peer.show(&raw));
    crossing.network = Some(peer);
    Some(crossing)
}

fn across_filled(scene: &Scene<'_>, log: &EthLog) -> Option<Crossing> {
    let [_, origin, deposit, _] = log.topics() else {
        return None;
    };
    if !by(log, spokes(scene.chain)) {
        return None;
    }
    let data = log.data();
    let origin = U256::from_be_bytes(origin.0);
    let id = across_order(origin, deposit);
    let mut crossing = Crossing::new(ACROSS, id, Side::Arrival, *log.address());
    crossing.nonce = Some(*deposit);
    crossing.network = Some(network(ACROSS, &origin.to_string()));
    crossing.token = holder(data, 1);
    crossing.party = Some(holder(data, 11)?);
    crossing.amount = Some(number(data, 13)?);
    Some(crossing)
}

fn symbiosis_sent(scene: &Scene<'_>, log: &EthLog) -> Option<Crossing> {
    let [_, from, _, _] = log.topics() else {
        return None;
    };
    if !by(log, portals(scene.chain)) {
        return None;
    }
    let data = log.data();
    let mut routes = scene
        .logs()
        .iter()
        .filter(|log| log.topics().first() == Some(&SYMBIOSIS_ROUTE));
    let route = routes
        .next()
        .filter(|_| routes.next().is_none())
        .and_then(|route| symbiosis_route(route.data()));
    let mut crossing = Crossing::new(SYMBIOSIS, word(data, 0)?, Side::Departure, *log.address());
    crossing.party = Some(EthAddress::from_word(*from));
    crossing.sent = Some(number(data, 2)?);
    crossing.token = holder(data, 3);
    if let Some((number, recipient)) = route {
        let peer = network(SYMBIOSIS, &number.to_string());
        crossing.recipient = Some(peer.show(&recipient));
        crossing.network = Some(peer);
    }
    Some(crossing)
}

fn symbiosis_route(data: &[u8]) -> Option<(U256, B256)> {
    let mint = blob(data, 1)?.strip_prefix(&META_MINT)?;
    let burn = blob(nested(mint, 0)?, 11)?.strip_prefix(&META_BURN)?;
    let burn = nested(burn, 0)?;
    Some((number(burn, 12)?, word(burn, 8)?))
}

fn symbiosis_received(scene: &Scene<'_>, log: &EthLog) -> Option<Crossing> {
    let [_, _, id, to] = log.topics() else {
        return None;
    };
    if !by(log, portals(scene.chain)) {
        return None;
    }
    let mut crossing = Crossing::new(SYMBIOSIS, *id, Side::Arrival, *log.address());
    crossing.party = Some(EthAddress::from_word(*to));
    crossing.amount = Some(number(log.data(), 0)?);
    crossing.token = holder(log.data(), 2);
    Some(crossing)
}

fn butter_chain(raw: &B256, at: usize) -> Option<String> {
    let raw: [u8; 8] = raw.get(at..at.checked_add(8)?)?.try_into().ok()?;
    Some(u64::from_be_bytes(raw).to_string())
}

fn butter_out(scene: &Scene<'_>, log: &EthLog) -> Option<Crossing> {
    let [_, id, route] = log.topics() else {
        return None;
    };
    if !by(log, butters(scene.chain)) {
        return None;
    }
    let payload = blob(log.data(), 0)?;
    let mut crossing = Crossing::new(BUTTER, *id, Side::Departure, *log.address());
    crossing.network = Some(network(BUTTER, &butter_chain(route, 8)?));
    crossing.token = holder(payload, 2);
    crossing.sent = number(payload, 3);
    Some(crossing)
}

fn butter_in(scene: &Scene<'_>, log: &EthLog) -> Option<Crossing> {
    let [_, id, route] = log.topics() else {
        return None;
    };
    if !by(log, butters(scene.chain)) {
        return None;
    }
    let data = log.data();
    let mut crossing = Crossing::new(BUTTER, *id, Side::Arrival, *log.address());
    crossing.network = Some(network(BUTTER, &butter_chain(route, 0)?));
    crossing.token = holder(data, 0);
    crossing.amount = Some(number(data, 1)?);
    crossing.party = holder(data, 2);
    Some(crossing)
}

fn allbridge_sent(scene: &Scene<'_>, log: &EthLog) -> Option<Crossing> {
    if !by(log, allbridges(scene.chain)) {
        return None;
    }
    let data = log.data();
    let mut messages = scene.from(messengers(scene.chain), ALLBRIDGE_MESSAGE_SENT);
    let id = messages.next()?.topics().get(1).copied()?;
    if messages.next().is_some() {
        return None;
    }
    let peer = network(ALLBRIDGE, &number(data, 2)?.to_string());
    let mut crossing = Crossing::new(ALLBRIDGE, id, Side::Departure, *log.address());
    crossing.recipient = word(data, 1).map(|raw| peer.show(&raw));
    crossing.network = Some(peer);
    let inner = number(data, 0)?;
    let mut paid = scene.logs().iter().filter(|log| {
        log.topics().first() == Some(&ALLBRIDGE_SWAPPED) && number(log.data(), 3) == Some(inner)
    });
    if let (Some(pool), None) = (paid.next(), paid.next()) {
        crossing.vault = Some(*pool.address());
        crossing.party = holder(pool.data(), 0);
        crossing.token = holder(pool.data(), 1);
        crossing.sent = number(pool.data(), 2);
    }
    Some(crossing)
}

fn allbridge_received(scene: &Scene<'_>, log: &EthLog) -> Option<Crossing> {
    if !by(log, allbridges(scene.chain)) {
        return None;
    }
    let data = log.data();
    let id = word(data, 4)?;
    let mut crossing = Crossing::new(ALLBRIDGE, id, Side::Arrival, *log.address());
    crossing.network = Some(network(ALLBRIDGE, &id[0].to_string()));
    crossing.amount = Some(number(data, 0)?);
    crossing.party = holder(data, 1);
    Some(crossing)
}

fn thorchain_deposit(scene: &Scene<'_>, log: &EthLog) -> Option<Crossing> {
    let [_, vault, token] = log.topics() else {
        return None;
    };
    if !by(log, thorchains(scene.chain)) {
        return None;
    }
    let data = log.data();
    let id = *scene.mined.tx().tx_hash();
    let mut crossing = Crossing::new(THORCHAIN, id, Side::Departure, *log.address());
    crossing.vault = Some(EthAddress::from_word(*vault));
    crossing.token = Some(EthAddress::from_word(*token));
    crossing.sent = Some(number(data, 0)?);
    let (place, recipient) = blob(data, 1)
        .and_then(|raw| std::str::from_utf8(raw).ok())
        .and_then(thorchain_route)?;
    crossing.network = Some(network(THORCHAIN, place));
    crossing.recipient = Some(recipient.to_owned());
    Some(crossing)
}

fn thorchain_route(memo: &str) -> Option<(&str, &str)> {
    let mut parts = memo.split(':');
    let action = parts.next()?;
    if !["=", "s", "swap"].contains(&action.to_ascii_lowercase().as_str()) {
        return None;
    }
    let asset = parts.next()?;
    let recipient = parts.next()?.split('/').next()?;
    let place = asset.split(['.', '~', '-', '/']).next()?;
    let place = match place.to_ascii_lowercase().as_str() {
        "e" => "ETH",
        "b" => "BTC",
        "l" => "LTC",
        "d" => "DOGE",
        "c" => "BCH",
        "a" => "AVAX",
        "g" => "GAIA",
        "x" => "XRP",
        _ => place,
    };
    let sane = |text: &str| {
        !text.is_empty()
            && text.len() <= 120
            && text
                .chars()
                .all(|sign| sign.is_ascii_alphanumeric() || sign == '-' || sign == '_')
    };
    (sane(place) && sane(recipient)).then_some((place, recipient))
}
