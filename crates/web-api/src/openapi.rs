use utoipa::OpenApi;
use utoipa::openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme};

use crate::routes;

struct ObserverAuth;

impl utoipa::Modify for ObserverAuth {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "api_key",
                SecurityScheme::Http(
                    HttpBuilder::new()
                        .scheme(HttpAuthScheme::Bearer)
                        .bearer_format("lsk_…")
                        .description(Some(
                            "An api key from /api-keys, sent as Authorization: Bearer lsk_…",
                        ))
                        .build(),
                ),
            );
            components.add_security_scheme(
                "observer_token",
                SecurityScheme::Http(
                    HttpBuilder::new()
                        .scheme(HttpAuthScheme::Bearer)
                        .bearer_format("token")
                        .description(Some("The accounts.observer.token the agent posts with"))
                        .build(),
                ),
            );
        }
    }
}

#[derive(OpenApi)]
#[openapi(
    modifiers(&ObserverAuth),
    components(schemas(
        crate::dto::label_table::LabelOriginDto,
        crate::dto::tasks::StoppableKind,
    )),
    info(
        title = "Ledgerscope API",
        description = "Address graphs and index coverage over indexed transactions of Ethereum, Tron and other EVM chains, with traces across bridges between Ethereum and Tron.",
    ),
    paths(
        routes::chains,
        routes::graph,
        routes::raw::low_level_graph,
        routes::taint_graph,
        routes::coverage,
        routes::head,
        routes::aligned,
        routes::passages::crossings,
        routes::histogram,
        routes::screener::activity,
        routes::auth::auth_config,
        routes::auth::register,
        routes::auth::login,
        routes::auth::logout,
        routes::auth::logout_everywhere,
        routes::auth::me,
        routes::auth::update_me,
        routes::auth::change_password,
        routes::teams::teams,
        routes::teams::directory,
        routes::teams::create_team,
        routes::teams::team,
        routes::teams::rename_team,
        routes::teams::delete_team,
        routes::teams::add_member,
        routes::teams::change_role,
        routes::teams::remove_member,
        routes::cases::cases,
        routes::cases::create_case,
        routes::cases::case,
        routes::cases::update_case,
        routes::cases::delete_case,
        routes::cases::case_canvases,
        routes::cases::attach_canvas,
        routes::cases::detach_canvas,
        routes::cases::guests,
        routes::cases::invite_guest,
        routes::cases::dismiss_guest,
        routes::cases::previews,
        routes::cases::shared_addresses,
        routes::cases::comments,
        routes::cases::add_comment,
        routes::cases::update_comment,
        routes::cases::delete_comment,
        routes::cases::comment_versions,
        routes::cases::case_log,
        routes::cases::team_log,
        routes::cases::own_log,
        routes::cases::report_exported,
        routes::canvases::canvases,
        routes::canvases::create_canvas,
        routes::canvases::canvas,
        routes::canvases::versions,
        routes::canvases::autosave,
        routes::canvases::delete_version,
        routes::canvases::update_canvas,
        routes::canvases::delete_canvas,
        routes::canvases::transfer,
        routes::canvases::shares,
        routes::canvases::share,
        routes::canvases::unshare,
        routes::canvases::links,
        routes::canvases::create_link,
        routes::canvases::revoke_link,
        routes::canvases::public_canvas,
        routes::label_sources::label_sources,
        routes::label_sources::fetch,
        routes::label_sources::stored_labels,
        routes::label_sources::progress,
        routes::label_sources::control,
        routes::label_marks::label_marks,
        routes::label_marks::set_label_mark,
        routes::label_marks::label_mark_versions,
        routes::label_marks::delete_label_mark_version,
        routes::raw::backfill_status,
        routes::raw::start_backfill,
        routes::raw::cancel_backfill,
        routes::raw::raw_transaction,
        routes::raw::raw_transactions,
        routes::raw::raw_missing,
        routes::raw::stored_coverage,
        routes::raw::node_data,
        routes::raw::survey_nodes,
        routes::label_table::label_table,
        routes::label_table::bulk_labels,
        routes::labels::labels,
        routes::labels::create_label,
        routes::labels::create_labels,
        routes::labels::update_label,
        routes::labels::delete_label,
        routes::labels::label_versions,
        routes::labels::delete_label_version,
        routes::registry::address,
        routes::registry::lookup,
        routes::registry::create_cluster,
        routes::registry::cluster,
        routes::registry::members,
        routes::registry::add_members,
        routes::registry::history,
        routes::registry::merge,
        routes::registry::split,
        routes::registry::revert,
        routes::registry::create_attribution,
        routes::registry::attribution,
        routes::registry::retire_attribution,
        routes::graph_entities::graph_entities,
        routes::graph_entities::interplay,
        routes::graph_entities::scan,
        routes::risk::lookup,
        routes::risk::feeds,
        routes::risk::rule_sets,
        routes::risk::save_rule_set,
        routes::risk::save_team_rule_set,
        routes::risk::crossings,
        routes::risk::watches,
        routes::risk::add_watches,
        routes::risk::remove_watch,
        routes::risk::watch_events,
        routes::risk::case_watches,
        routes::risk::add_case_watches,
        routes::risk::remove_case_watch,
        routes::risk::case_watch_events,
        routes::graph_entities::dismiss,
        routes::graph_entities::restore,
        routes::entities::entities,
        routes::entities::create_entity,
        routes::entities::entity,
        routes::entities::update_entity,
        routes::entities::entity_clusters,
        routes::entities::add_addresses,
        routes::entities::add_exchange_addresses,
        routes::entities::entity_attributions,
        routes::entities::add_fact,
        routes::entities::retire_fact,
        routes::entities::add_relation,
        routes::entities::retire_relation,
        routes::identity::fields,
        routes::identity::create_field,
        routes::identity::update_field,
        routes::identity::retire_field,
        routes::identity::unknown_fields,
        routes::identity::adopt_unknown,
        routes::identity::retire_unknown,
        routes::identity::claims,
        routes::identity::submit_claim,
        routes::identity::accept_claim,
        routes::identity::reject_claim,
        routes::categories::categories,
        routes::categories::create_category,
        routes::categories::update_category,
        routes::categories::delete_category,
        routes::api_keys::api_keys,
        routes::api_keys::create_api_key,
        routes::api_keys::revoke_api_key,
        routes::rpc_nodes::rpc_nodes,
        routes::rpc_nodes::add_rpc_node,
        routes::rpc_nodes::delete_rpc_node,
        routes::rpc_nodes::update_rpc_node,
        routes::rpc_pool::list,
        routes::rpc_pool::add,
        routes::rpc_pool::update,
        routes::rpc_pool::remove,
        routes::rpc_pool::discover,
        routes::rpc_pool::discovery,
        routes::rpc_pool::cancel_discovery,
        routes::rpc_pool::add_discovered,
        routes::tls::ingest,
        routes::tls::links,
        routes::tls::correlate,
        routes::tls::reset,
        routes::monitor::calls,
        routes::monitor::nodes,
        routes::monitor::scans,
        routes::monitor::stream,
        routes::tasks::tasks,
        routes::tasks::stop_task,
        routes::info::usage,
        routes::valuations::value,
        routes::valuations::currencies,
    ),
    tags(
        (name = "chains", description = "Chains the server explores"),
        (name = "graph", description = "Address graph exploration"),
        (name = "coverage", description = "What the index already holds"),
        (name = "screener", description = "When an address was active, read from an outside explorer"),
        (name = "auth", description = "Accounts and cookie sessions"),
        (name = "teams", description = "Teams, members and roles"),
        (name = "canvases", description = "Saved canvases, sharing and public links"),
        (name = "risk", description = "Sanctions and issuer freezes with their dates, versioned risk rules, watched addresses and the other side of a bridge crossing"),
        (name = "cases", description = "Cases with their canvases, comments, open questions and the activity log"),
        (name = "labels", description = "Your own and your teams' address labels"),
        (name = "registry", description = "Address lookup, clusters with merge, split and revert, attributions to entities"),
        (name = "entities", description = "Organisations, people, protocols and unknown actors, global or your teams' own"),
        (name = "identity", description = "Configurable identity fields, facts and relations with provenance, claims from collectors"),
        (name = "categories", description = "The category tree that sets an entity's risk"),
        (name = "api-keys", description = "Bearer keys for scripts, providers and agents"),
        (name = "rpc-nodes", description = "Your own rpc nodes, asked first on your requests"),
        (name = "monitor", description = "Live rpc calls, node health and block scans"),
        (name = "info", description = "Disk and rpc traffic the server takes"),
        (name = "valuations", description = "What amounts were worth in a currency at the moment they moved"),
        (name = "tls", description = "Passive tls traffic analysis of rpc clients and ip to wallet links"),
    ),
)]
pub struct ApiDoc;

#[cfg(test)]
mod tests {
    use super::*;

    fn named(value: &serde_json::Value, found: &mut std::collections::BTreeSet<String>) {
        match value {
            serde_json::Value::Object(map) => {
                if let Some(name) = map
                    .get("$ref")
                    .and_then(|name| name.as_str())
                    .and_then(|name| name.strip_prefix("#/components/schemas/"))
                {
                    found.insert(name.to_owned());
                }
                map.values().for_each(|value| named(value, found));
            }
            serde_json::Value::Array(list) => list.iter().for_each(|value| named(value, found)),
            _ => {}
        }
    }

    #[test]
    fn every_schema_the_spec_names_is_described() {
        let spec = serde_json::to_value(ApiDoc::openapi()).unwrap();
        let mut found = Default::default();
        named(&spec, &mut found);
        found.retain(|name| !spec["components"]["schemas"][name].is_object());
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn every_route_reaches_the_spec() {
        let spec = serde_json::to_value(ApiDoc::openapi()).unwrap();

        assert!(spec["paths"]["/chains"]["get"].is_object());
        assert!(spec["paths"]["/graph"]["post"].is_object());
        assert!(spec["paths"]["/graph/low-level"]["post"].is_object());
        assert!(spec["components"]["schemas"]["LowLevelRequest"].is_object());
        assert!(
            spec["components"]["schemas"]["NativeDetailResponse"]["oneOf"]
                .as_array()
                .is_some_and(|kinds| kinds.len() == 7)
        );
        assert!(spec["paths"]["/graph/taint"]["post"].is_object());
        assert!(spec["paths"]["/graph/entities"]["post"].is_object());
        assert!(spec["paths"]["/graph/entities/interplay"]["post"].is_object());
        assert!(spec["paths"]["/coverage"]["get"].is_object());
        assert!(spec["paths"]["/coverage/histogram"]["get"].is_object());
        assert!(spec["paths"]["/auth/login"]["post"].is_object());
        assert!(spec["paths"]["/teams/{team_id}/members/{user_id}"]["patch"].is_object());
        assert!(spec["paths"]["/canvases/{canvas_id}"]["patch"].is_object());
        assert!(spec["paths"]["/public/canvases/{token}"]["get"].is_object());
        assert!(spec["paths"]["/labels"]["get"].is_object());
        assert!(spec["paths"]["/label-sources"]["get"].is_object());
        assert!(spec["paths"]["/label-sources/fetch"]["post"].is_object());
        assert!(spec["paths"]["/monitor/stream"]["get"].is_object());
        assert!(spec["paths"]["/rpc-nodes/{node_id}"]["delete"].is_object());
        assert!(spec["paths"]["/valuations"]["post"].is_object());
        assert!(spec["paths"]["/valuations/currencies"]["get"].is_object());
        assert!(spec["paths"]["/info/usage"]["get"].is_object());
        assert!(spec["components"]["schemas"]["GraphResponse"].is_object());
        assert!(spec["paths"]["/addresses/{chain}/{address}"]["get"].is_object());
        assert!(spec["paths"]["/addresses/lookup"]["post"].is_object());
        assert!(spec["paths"]["/clusters/{cluster_id}/split"]["post"].is_object());
        assert!(spec["paths"]["/clusters/operations/{op_id}/revert"]["post"].is_object());
        assert!(spec["paths"]["/attributions/{attribution_id}"]["delete"].is_object());
        assert!(spec["paths"]["/entities/{entity_id}/facts"]["post"].is_object());
        assert!(spec["paths"]["/entities/exchange-addresses"]["post"].is_object());
        assert!(spec["paths"]["/identity/fields/{field_id}"]["patch"].is_object());
        assert!(spec["paths"]["/identity/claims/{claim_id}/accept"]["post"].is_object());
        assert!(spec["paths"]["/categories/{category_id}"]["patch"].is_object());
        assert!(spec["paths"]["/api-keys"]["post"].is_object());
        assert_eq!(
            spec["paths"]["/coverage/histogram"]["get"]["parameters"][2]["name"],
            serde_json::json!("buckets")
        );
    }

    #[test]
    fn registry_kinds_reach_the_spec_as_enums() {
        let spec = serde_json::to_value(ApiDoc::openapi()).unwrap();
        let schemas = &spec["components"]["schemas"];

        assert!(
            schemas["ProvenanceRequest"]["properties"]["method"]["enum"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!("sanctions_list"))
        );
        assert!(
            schemas["FieldResponse"]["properties"]["kind"]["enum"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!("enum"))
        );
        assert!(schemas["ErrorResponse"]["properties"]["code"].is_object());
    }

    #[test]
    fn a_node_carries_its_actor_into_the_spec() {
        let spec = serde_json::to_value(ApiDoc::openapi()).unwrap();

        assert!(spec["components"]["schemas"]["NodeResponse"].is_object());
        assert!(spec["components"]["schemas"]["ActorResponse"].is_object());
    }
}
