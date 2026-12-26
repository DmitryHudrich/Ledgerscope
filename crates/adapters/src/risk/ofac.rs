use std::{io, time::Duration};

use application::risk::{NewListing, SanctionsSource, Snapshot, listings::ANY_EVM};
use domain::eth::EthAddress;

use crate::eth::tron::TRON_MAINNET;

const SDN_URL: &str = "https://www.treasury.gov/ofac/downloads/sdn.xml";
const CLIENT_NAME: &str = "sanctions-list-reader/1.0";
const TIMEOUT: Duration = Duration::from_secs(180);
const MAX_BYTES: usize = 256 * 1024 * 1024;
const CURRENCY: &str = "Digital Currency Address - ";

pub struct OfacList {
    client: reqwest::Client,
}

impl OfacList {
    pub fn new(client: reqwest::Client) -> Self {
        Self { client }
    }
}

#[async_trait::async_trait]
impl SanctionsSource for OfacList {
    async fn snapshot(&self) -> Result<Snapshot, io::Error> {
        let failed = |error: reqwest::Error| {
            io::Error::other(format!(
                "the ofac list did not come: {}",
                error.without_url()
            ))
        };
        let mut response = self
            .client
            .get(SDN_URL)
            .header(reqwest::header::USER_AGENT, CLIENT_NAME)
            .timeout(TIMEOUT)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(failed)?;
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(failed)? {
            if body.len() + chunk.len() > MAX_BYTES {
                return Err(io::Error::other("the ofac list is too large"));
            }
            body.extend_from_slice(&chunk);
        }
        let text = String::from_utf8_lossy(&body);
        if !text.trim_end().ends_with("</sdnList>") {
            return Err(io::Error::other("the ofac list is cut short"));
        }
        Ok(parse(&text))
    }
}

fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let start = text.find(open)? + open.len();
    let end = text[start..].find(close)? + start;
    Some(&text[start..end])
}

fn plain(text: &str) -> String {
    text.trim()
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn place(raw: &str) -> Option<(u64, EthAddress)> {
    let raw = raw.trim();
    let chain = if raw.starts_with("0x") && raw.len() == 42 {
        ANY_EVM
    } else if raw.starts_with('T') && raw.len() == 34 {
        TRON_MAINNET
    } else {
        return None;
    };
    EthAddress::parse_any(raw)
        .ok()
        .map(|address| (chain, address))
}

pub(super) fn parse(text: &str) -> Snapshot {
    let edition = between(text, "<Publish_Date>", "</Publish_Date>")
        .map(plain)
        .unwrap_or_default();
    let mut listings = Vec::new();
    for chunk in text.split("<sdnEntry>").skip(1) {
        let entry = chunk.split("</sdnEntry>").next().unwrap_or(chunk);
        if !entry.contains(CURRENCY) {
            continue;
        }
        let head = entry.split("<akaList>").next().unwrap_or(entry);
        let uid = between(head, "<uid>", "</uid>")
            .map(plain)
            .unwrap_or_default();
        let last = between(head, "<lastName>", "</lastName>").map(plain);
        let first = between(head, "<firstName>", "</firstName>").map(plain);
        let name = [first, last]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
        let programs = between(entry, "<programList>", "</programList>")
            .map(|list| {
                list.split("<program>")
                    .skip(1)
                    .filter_map(|part| part.split("</program>").next())
                    .map(plain)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        for part in entry.split("<idType>").skip(1) {
            let Some(kind) = part
                .split("</idType>")
                .next()
                .and_then(|kind| kind.trim().strip_prefix(CURRENCY))
            else {
                continue;
            };
            let Some((chain_id, address)) =
                between(part, "<idNumber>", "</idNumber>").and_then(place)
            else {
                continue;
            };
            listings.push(NewListing {
                chain_id,
                address,
                name: name.clone(),
                evidence: format!(
                    "OFAC SDN entry {uid}, programs: {programs}, listed as {kind}; the list gives no designation date"
                ),
            });
        }
    }
    Snapshot { edition, listings }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "<sdnList><publshInformation><Publish_Date>12/18/2026</Publish_Date></publshInformation>\
<sdnEntry><uid>36</uid><lastName>PLAIN AIRLINES</lastName></sdnEntry>\
<sdnEntry><uid>77</uid><firstName>Ivan</firstName><lastName>A &amp; B</lastName>\
<programList><program>CYBER2</program><program>DPRK3</program></programList><idList>\
<id><uid>1</uid><idType>Digital Currency Address - XBT</idType><idNumber>12aNKp2iDKuhEde2YfPdd4DFGenRUTKupL</idNumber></id>\
<id><uid>2</uid><idType>Digital Currency Address - ETH</idType><idNumber>0x252a8bd2319d8a555b872990601221b3a2053bce</idNumber></id>\
<id><uid>3</uid><idType>Digital Currency Address - USDT</idType><idNumber>TX2Ut1reF59i2WPzsYVoMfA25EkUkavnd5</idNumber></id>\
<id><uid>4</uid><idType>Digital Currency Address - TRX</idType><idNumber>broken</idNumber></id>\
</idList></sdnEntry></sdnList>";

    #[test]
    fn evm_and_tron_addresses_are_read_with_their_owner() {
        let snapshot = parse(LIST);
        assert_eq!(snapshot.edition, "12/18/2026");
        assert_eq!(snapshot.listings.len(), 2);
        assert_eq!(snapshot.listings[0].chain_id, ANY_EVM);
        assert_eq!(snapshot.listings[0].name, "Ivan A & B");
        assert!(snapshot.listings[0].evidence.contains("CYBER2, DPRK3"));
        assert_eq!(snapshot.listings[1].chain_id, TRON_MAINNET);
    }

    #[test]
    fn a_broken_document_yields_nothing() {
        assert!(parse("<html>busy</html>").listings.is_empty());
        assert!(
            parse("<sdnEntry><idType>Digital Currency Address - ETH")
                .listings
                .is_empty()
        );
    }
}
