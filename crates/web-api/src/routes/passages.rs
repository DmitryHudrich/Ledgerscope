use std::str::FromStr;

use alloy_primitives::TxHash;
use axum::{Json, Router, extract::State, routing::post};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use domain::eth::EthAddress;

use crate::{
    auth::MaybeActor,
    dto::{ChainParam, parse_address_on, taint::CrossingLinkResponse},
    passages::{self, Passage, Touch},
    routes::{ApiError, ErrorResponse, chain},
    state::AppState,
};

const MAX_TOUCHES: usize = 5_000;

pub fn router() -> Router<AppState> {
    Router::new().route("/graph/crossings", post(crossings))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct TouchRequest {
    pub tx_hash: String,
    pub from: String,
    pub to: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CrossingsRequest {
    #[serde(default)]
    pub chain: Option<ChainParam>,
    pub transfers: Vec<TouchRequest>,
    #[serde(default)]
    pub bridge_dataset: bool,
}

#[derive(Serialize, ToSchema)]
pub struct PartyResponse {
    chain_id: u64,
    address: String,
}

impl From<(u64, EthAddress)> for PartyResponse {
    fn from((chain_id, address): (u64, EthAddress)) -> Self {
        Self {
            chain_id,
            address: address.to_string(),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct PassageResponse {
    link: CrossingLinkResponse,
    from: Option<PartyResponse>,
    to: Option<PartyResponse>,
}

impl From<&Passage> for PassageResponse {
    fn from(passage: &Passage) -> Self {
        Self {
            link: CrossingLinkResponse::new(&passage.link),
            from: passage.from.map(PartyResponse::from),
            to: passage.to.map(PartyResponse::from),
        }
    }
}

#[utoipa::path(
    post,
    path = "/graph/crossings",
    tag = "graph",
    request_body = CrossingsRequest,
    responses(
        (status = OK, description = "Bridge transfers among the given ones, with the other side found by the order id of the bridge", body = Vec<PassageResponse>),
        (status = BAD_REQUEST, description = "The request is malformed or over the limits", body = ErrorResponse),
        (status = NOT_FOUND, description = "The chain is not served here", body = ErrorResponse),
    ),
)]
pub(crate) async fn crossings(
    State(state): State<AppState>,
    MaybeActor(actor): MaybeActor,
    Json(request): Json<CrossingsRequest>,
) -> Result<Json<Vec<PassageResponse>>, ApiError> {
    if request.transfers.len() > MAX_TOUCHES {
        return Err(ApiError::bad_request(format!(
            "at most {MAX_TOUCHES} transfers at a time"
        )));
    }
    let selector = request.chain.as_ref().map(|chain| chain.selector());
    let chain_id = chain(&state, selector.as_deref())?.meta().chain_id;
    let touches = request
        .transfers
        .iter()
        .map(|touch| {
            Ok(Touch {
                tx: TxHash::from_str(touch.tx_hash.trim()).map_err(|_| {
                    ApiError::bad_request(format!("{} is not a transaction hash", touch.tx_hash))
                })?,
                from: parse_address_on(chain_id, &touch.from).map_err(ApiError::bad_request)?,
                to: parse_address_on(chain_id, &touch.to).map_err(ApiError::bad_request)?,
            })
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    let markers = crate::risk::markers(&state, chain_id, actor.as_ref()).await?;
    let personal = state
        .personal_rpc(actor.as_ref().map(|actor| &actor.user))
        .await;
    let found = personal
        .scope(passages::find(
            &state,
            chain_id,
            request.bridge_dataset,
            &touches,
            &markers,
        ))
        .await;
    Ok(Json(found.iter().map(PassageResponse::from).collect()))
}
