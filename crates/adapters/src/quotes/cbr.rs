use std::{collections::BTreeMap, io};

use application::eth::FxSource;
use domain::eth::{Currency, Fixed};
use reqwest::Client;

use crate::quotes::{date_of, day_from, fetch};

const SOURCE: &str = "cbr";
const URL: &str = "https://www.cbr.ru/scripts/XML_dynamic.asp";
const RUBLE: &str = "RUB";
const DOLLAR_ID: &str = "R01235";
const CURRENCIES: &[(&str, &str)] = &[
    ("AED", "R01230"),
    ("AMD", "R01060"),
    ("AZN", "R01020A"),
    ("BYN", "R01090B"),
    ("EGP", "R01240"),
    ("GEL", "R01210"),
    ("KGS", "R01370"),
    ("KZT", "R01335"),
    ("MDL", "R01500"),
    ("QAR", "R01355"),
    ("RSD", "R01805F"),
    ("SAR", "R01580"),
    ("TJS", "R01670"),
    ("TMT", "R01710A"),
    ("UAH", "R01720"),
    ("UZS", "R01717"),
    ("VND", "R01150"),
];

pub struct CbrRates {
    http_client: Client,
}

impl CbrRates {
    pub fn new(http_client: Client) -> Self {
        Self { http_client }
    }

    async fn rubles(
        &self,
        id: &str,
        from: u32,
        to: u32,
    ) -> Result<BTreeMap<u32, Fixed>, io::Error> {
        let request = self.http_client.get(URL).query(&[
            ("date_req1", slashed(from)?),
            ("date_req2", slashed(to)?),
            ("VAL_NM_RQ", id.to_owned()),
        ]);
        let text = fetch(request).await?.unwrap_or_default();
        if !text.contains("<ValCurs") {
            return Err(io::Error::other("the answer is not a table of rates"));
        }
        Ok(read(&text))
    }
}

fn slashed(day: u32) -> Result<String, io::Error> {
    let date = date_of(day)?;
    Ok(format!(
        "{:02}/{:02}/{}",
        date.day(),
        u8::from(date.month()),
        date.year()
    ))
}

fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(open)?;
    Some(rest.split_once(close)?.0)
}

fn read(text: &str) -> BTreeMap<u32, Fixed> {
    text.split("<Record ")
        .skip(1)
        .filter_map(|record| {
            let mut date = between(record, "Date=\"", "\"")?.splitn(3, '.');
            let (day, month, year) = (date.next()?, date.next()?, date.next()?);
            let nominal: Fixed = between(record, "<Nominal>", "</Nominal>")?.parse().ok()?;
            let value: Fixed = between(record, "<Value>", "</Value>")?
                .replace(',', ".")
                .parse()
                .ok()?;
            let rate = value.ratio(nominal).filter(|rate| !rate.is_zero())?;
            Some((day_from(year, month, day)?, rate))
        })
        .collect()
}

#[async_trait::async_trait]
impl FxSource for CbrRates {
    fn name(&self) -> &str {
        SOURCE
    }

    fn currencies(&self) -> Vec<Currency> {
        CURRENCIES
            .iter()
            .map(|(code, _)| *code)
            .chain([RUBLE])
            .filter_map(|code| code.parse().ok())
            .collect()
    }

    async fn published(
        &self,
        currency: Currency,
        from_day: u32,
        to_day: u32,
    ) -> Result<BTreeMap<u32, Fixed>, io::Error> {
        if currency.as_str() == RUBLE {
            return self.rubles(DOLLAR_ID, from_day, to_day).await;
        }
        let Some((_, id)) = CURRENCIES
            .iter()
            .find(|(code, _)| *code == currency.as_str())
        else {
            return Ok(BTreeMap::new());
        };
        let (dollar, own) = tokio::try_join!(
            self.rubles(DOLLAR_ID, from_day, to_day),
            self.rubles(id, from_day, to_day),
        )?;
        Ok(dollar
            .into_iter()
            .filter_map(|(day, dollar)| Some((day, dollar.ratio(*own.get(&day)?)?)))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rate_is_read_per_one_unit() {
        let text = r#"<?xml version="1.0"?><ValCurs ID="R01335">
<Record Date="24.12.2026" Id="R01335"><Nominal>100</Nominal><Value>16,5000</Value></Record>
<Record Date="garbage" Id="R01335"><Nominal>100</Nominal><Value>16,5</Value></Record>
<Record Date="25.12.2026" Id="R01335"><Nominal>0</Nominal><Value>16,5</Value></Record>
<Record Date="26.12.2026""#;

        let rates = read(text);

        assert_eq!(rates.len(), 1);
        assert_eq!(rates.values().next().unwrap().to_string(), "0.165");
        assert_eq!(
            *rates.keys().next().unwrap(),
            day_from("2026", "12", "24").unwrap()
        );
    }

    #[test]
    fn dates_are_asked_the_way_the_bank_writes_them() {
        let day = day_from("2026", "02", "03").unwrap();

        assert_eq!(slashed(day).unwrap(), "03/02/2026");
    }
}
