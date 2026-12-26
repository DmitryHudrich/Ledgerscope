use std::{
    collections::{BTreeMap, HashMap},
    io,
};

use application::eth::FxSource;
use domain::eth::{Currency, Fixed};
use reqwest::Client;

use crate::quotes::{date_of, day_from, fetch};

const SOURCE: &str = "ecb";
const URL: &str = "https://data-api.ecb.europa.eu/service/data/EXR";
const EURO: &str = "EUR";
const CURRENCIES: &[&str] = &[
    EURO, "AUD", "BRL", "CAD", "CHF", "CNY", "CZK", "DKK", "GBP", "HKD", "HUF", "IDR", "ILS",
    "INR", "ISK", "JPY", "KRW", "MXN", "MYR", "NOK", "NZD", "PHP", "PLN", "RON", "SEK", "SGD",
    "THB", "TRY", "ZAR",
];

pub struct EcbRates {
    http_client: Client,
}

impl EcbRates {
    pub fn new(http_client: Client) -> Self {
        Self { http_client }
    }
}

fn read(text: &str, currency: &str) -> Result<BTreeMap<u32, Fixed>, io::Error> {
    let mut lines = text.lines();
    let header: Vec<&str> = lines.next().unwrap_or_default().split(',').collect();
    let column = |name: &str| {
        header
            .iter()
            .position(|title| title.trim() == name)
            .ok_or_else(|| io::Error::other(format!("the table has no {name} column")))
    };
    let (code_at, day_at, value_at) = (
        column("CURRENCY")?,
        column("TIME_PERIOD")?,
        column("OBS_VALUE")?,
    );

    let mut per_euro: HashMap<(&str, u32), Fixed> = HashMap::new();
    for line in lines {
        let cells: Vec<&str> = line.split(',').collect();
        let (Some(code), Some(day), Some(value)) =
            (cells.get(code_at), cells.get(day_at), cells.get(value_at))
        else {
            continue;
        };
        let mut date = day.splitn(3, '-');
        let (Some(year), Some(month), Some(day)) = (date.next(), date.next(), date.next()) else {
            continue;
        };
        if let (Some(day), Ok(value)) = (day_from(year, month, day), value.parse::<Fixed>()) {
            per_euro.insert((code, day), value);
        }
    }

    Ok(per_euro
        .iter()
        .filter(|((code, _), _)| *code == Currency::USD.as_str())
        .filter_map(|((_, day), dollars)| {
            let units = if currency == EURO {
                Fixed::one()
            } else {
                *per_euro.get(&(currency, *day))?
            };
            let rate = units.ratio(*dollars).filter(|rate| !rate.is_zero())?;
            Some((*day, rate))
        })
        .collect())
}

#[async_trait::async_trait]
impl FxSource for EcbRates {
    fn name(&self) -> &str {
        SOURCE
    }

    fn currencies(&self) -> Vec<Currency> {
        CURRENCIES
            .iter()
            .filter_map(|code| code.parse().ok())
            .collect()
    }

    async fn published(
        &self,
        currency: Currency,
        from_day: u32,
        to_day: u32,
    ) -> Result<BTreeMap<u32, Fixed>, io::Error> {
        let wanted = if currency.as_str() == EURO {
            Currency::USD.to_string()
        } else {
            format!("{}+{currency}", Currency::USD)
        };
        let request = self
            .http_client
            .get(format!("{URL}/D.{wanted}.EUR.SP00.A"))
            .query(&[
                ("startPeriod", date_of(from_day)?.to_string()),
                ("endPeriod", date_of(to_day)?.to_string()),
                ("format", "csvdata".to_owned()),
                ("detail", "dataonly".to_owned()),
            ]);
        match fetch(request).await? {
            Some(text) if !text.trim().is_empty() => read(&text, currency.as_str()),
            _ => Ok(BTreeMap::new()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "KEY,FREQ,CURRENCY,CURRENCY_DENOM,EXR_TYPE,EXR_SUFFIX,TIME_PERIOD,OBS_VALUE
EXR.D.CHF.EUR.SP00.A,D,CHF,EUR,SP00,A,2026-12-10,0.93
EXR.D.CHF.EUR.SP00.A,D,CHF,EUR,SP00,A,2026-12-11,
EXR.D.USD.EUR.SP00.A,D,USD,EUR,SP00,A,2026-12-10,1.24
EXR.D.USD.EUR.SP00.A,D,USD,EUR,SP00,A,2026-12-11,1.25
";

    #[test]
    fn francs_are_crossed_through_the_euro() {
        let rates = read(TABLE, "CHF").unwrap();

        assert_eq!(rates.len(), 1);
        assert_eq!(rates.values().next().unwrap().to_string(), "0.75");
    }

    #[test]
    fn the_euro_is_the_inverse_of_the_dollar() {
        let rates = read(TABLE, "EUR").unwrap();

        assert_eq!(rates.values().last().unwrap().to_string(), "0.8");
    }

    #[test]
    fn a_table_of_another_shape_is_an_error() {
        assert!(read("<html></html>", "CHF").is_err());
    }
}
