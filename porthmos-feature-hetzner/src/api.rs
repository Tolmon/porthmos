//! The few calls of the Hetzner Cloud API this needs. Every call is sent once: a caller that may repeat one is a read.

use std::time::Duration;

use reqwest::{Method, StatusCode, redirect, retry};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::{Catalog, Image, Location, Order, Price, Refusal, ServerType, Token, keys};

pub(crate) const BASE: &str = "https://api.hetzner.cloud/v1";
const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_REPLY_BYTES: usize = 8 * 1024 * 1024;
const PAGE_SIZE: u32 = 50;
const MAX_PAGES: u64 = 40;
/// The server list is drawn whole, so it stops sooner.
const MAX_SERVER_PAGES: u64 = 10;
const MAX_MESSAGE_CHARS: usize = 300;
pub(crate) const MARKER_LABEL: &str = "porthmos-request";

pub(crate) struct Api {
    http: reqwest::Client,
    base: String,
    token: Token,
}

/// Why a call failed, and whether it can have changed anything.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Error {
    /// The API or the connection said no before anything was done.
    Refused(Refusal),
    /// The request left and no usable answer came back.
    Lost(Refusal),
}

impl From<Error> for Refusal {
    fn from(error: Error) -> Self {
        match error {
            Error::Refused(refusal) | Error::Lost(refusal) => refusal,
        }
    }
}

#[derive(Deserialize)]
struct Failed {
    error: ApiError,
}

#[derive(Deserialize)]
struct ApiError {
    code: String,
    message: String,
}

#[derive(Deserialize)]
pub(crate) struct WireServer {
    pub id: u64,
    pub name: String,
    pub status: String,
    pub public_net: PublicNet,
    pub server_type: Named,
    pub location: Named,
}

#[derive(Deserialize)]
pub(crate) struct PublicNet {
    pub ipv4: Option<Address>,
}

#[derive(Deserialize)]
pub(crate) struct Address {
    pub ip: String,
}

#[derive(Deserialize)]
pub(crate) struct Named {
    pub name: String,
}

#[derive(Deserialize)]
pub(crate) struct Created {
    pub server: WireServer,
    pub action: Action,
}

#[derive(Deserialize)]
pub(crate) struct Action {
    pub id: u64,
    pub status: String,
    pub error: Option<ActionError>,
}

#[derive(Deserialize)]
pub(crate) struct ActionError {
    pub message: String,
}

/// What a delete needs to know. Every field is required: a dialog must not guess what is lost.
#[derive(Deserialize)]
pub(crate) struct Detail {
    pub name: String,
    pub protection: Protection,
    pub backup_window: Option<String>,
    pub volumes: Vec<u64>,
    pub public_net: Nets,
}

#[derive(Deserialize)]
pub(crate) struct Protection {
    pub delete: bool,
}

#[derive(Deserialize)]
pub(crate) struct Nets {
    pub ipv4: Option<Assigned>,
    pub ipv6: Option<Assigned>,
    pub floating_ips: Vec<u64>,
}

#[derive(Deserialize)]
pub(crate) struct Assigned {
    pub id: u64,
}

#[derive(Deserialize)]
pub(crate) struct PrimaryAddress {
    pub ip: String,
    pub auto_delete: bool,
}

#[derive(Deserialize)]
struct Deleting {
    action: Action,
}

#[derive(Deserialize)]
struct WireKey {
    id: u64,
    public_key: String,
}

#[derive(Deserialize)]
struct WireLocation {
    name: String,
    city: String,
    country: String,
}

#[derive(Deserialize)]
struct WireType {
    name: String,
    cores: u32,
    memory: serde_json::Number,
    disk: u32,
    architecture: String,
    prices: Vec<WirePrice>,
    locations: Vec<Offer>,
}

#[derive(Deserialize)]
struct Offer {
    name: String,
    available: bool,
    deprecation: Option<Value>,
}

#[derive(Deserialize)]
struct WirePrice {
    location: String,
    price_hourly: Amount,
    price_monthly: Amount,
}

#[derive(Deserialize)]
struct Amount {
    gross: String,
}

#[derive(Deserialize)]
struct WireImage {
    name: Option<String>,
    description: String,
    architecture: String,
    deprecation: Option<Value>,
}

#[derive(Deserialize)]
struct Pricing {
    currency: String,
    primary_ips: Vec<PrimaryIp>,
}

#[derive(Deserialize)]
struct PrimaryIp {
    r#type: String,
    prices: Vec<WirePrice>,
}

fn price(prices: &[WirePrice], location: &str) -> Option<Price> {
    prices
        .iter()
        .find(|price| price.location == location)
        .map(|price| Price { hourly: price.price_hourly.gross.clone(), monthly: price.price_monthly.gross.clone() })
}

impl WireType {
    fn offered(&self) -> Vec<String> {
        self.locations
            .iter()
            .filter(|offer| offer.available && offer.deprecation.is_none())
            .filter(|offer| price(&self.prices, &offer.name).is_some())
            .map(|offer| offer.name.clone())
            .collect()
    }
}

impl Api {
    pub fn new(base: &str, token: Token) -> Result<Self, Refusal> {
        let http = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .redirect(redirect::Policy::none())
            .retry(retry::never())
            .https_only(base.starts_with("https:"))
            .build()
            .map_err(|_| Refusal::Unreachable)?;
        Ok(Self { http, base: base.to_string(), token })
    }

    async fn call<T: DeserializeOwned>(
        &self, method: Method, path: &str, query: &[(&str, &str)], body: Option<Value>,
    ) -> Result<T, Error> {
        let mut url =
            reqwest::Url::parse(&format!("{}{path}", self.base)).map_err(|_| Error::Refused(Refusal::Unreachable))?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        let mut request = self.http.request(method, url).bearer_auth(self.token.0.as_str());
        if let Some(body) = body {
            request = request.header("content-type", "application/json").body(body.to_string());
        }
        let mut response = request.send().await.map_err(|error| match error.is_connect() || error.is_builder() {
            true => Error::Refused(Refusal::Unreachable),
            false => Error::Lost(Refusal::Unreachable),
        })?;
        let status = response.status();
        let mut bytes = Zeroizing::new(Vec::new());
        while let Some(chunk) = response.chunk().await.map_err(|_| Error::Lost(Refusal::Unreachable))? {
            if bytes.len() + chunk.len() > MAX_REPLY_BYTES {
                return Err(Error::Lost(Refusal::Unreadable));
            }
            bytes.extend_from_slice(&chunk);
        }
        if status.is_success() {
            return serde_json::from_slice(&bytes).map_err(|_| Error::Lost(Refusal::Unreadable));
        }
        let refusal = match serde_json::from_slice::<Failed>(&bytes) {
            _ if status == StatusCode::UNAUTHORIZED => Refusal::BadToken,
            Ok(failed) => Refusal::Api(self.scrubbed(&format!("{}: {}", failed.error.code, failed.error.message))),
            Err(_) => Refusal::Api(status.to_string()),
        };
        Err(if status.is_client_error() { Error::Refused(refusal) } else { Error::Lost(refusal) })
    }

    pub fn scrubbed(&self, message: &str) -> String {
        message.replace(self.token.0.as_str(), "…").chars().take(MAX_MESSAGE_CHARS).collect()
    }

    async fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<T, Error> {
        self.call(Method::GET, path, query, None).await
    }

    /// One field of a reply.
    async fn field<T: DeserializeOwned>(&self, path: &str, field: &str) -> Result<T, Error> {
        let mut reply: Value = self.get(path, &[]).await?;
        serde_json::from_value(reply[field].take()).map_err(|_| Error::Lost(Refusal::Unreadable))
    }

    /// Every page of a list.
    async fn list<T: DeserializeOwned>(
        &self, path: &str, field: &str, query: &[(&str, &str)],
    ) -> Result<Vec<T>, Error> {
        Ok(self.pages(path, field, query, MAX_PAGES).await?.0)
    }

    /// At most `max_pages` pages of a list, and whether there was more than that.
    async fn pages<T: DeserializeOwned>(
        &self, path: &str, field: &str, query: &[(&str, &str)], max_pages: u64,
    ) -> Result<(Vec<T>, bool), Error> {
        let unreadable = |_| Error::Lost(Refusal::Unreadable);
        let per_page = PAGE_SIZE.to_string();
        let mut all = Vec::new();
        let mut page = 1;
        loop {
            let number = page.to_string();
            let mut asked = query.to_vec();
            asked.extend([("page", number.as_str()), ("per_page", per_page.as_str())]);
            let mut reply: Value = self.get(path, &asked).await?;
            all.extend(serde_json::from_value::<Vec<T>>(reply[field].take()).map_err(unreadable)?);
            match reply["meta"]["pagination"]["next_page"].as_u64() {
                Some(next) if next > page && next <= max_pages => page = next,
                next => {
                    // A page may hold more than was asked for.
                    let most = (max_pages * u64::from(PAGE_SIZE)) as usize;
                    let more = next.is_some_and(|next| next > page) || all.len() > most;
                    all.truncate(most);
                    return Ok((all, more));
                }
            }
        }
    }

    async fn types(&self) -> Result<Vec<WireType>, Error> {
        self.list("/server_types", "server_types", &[]).await
    }

    async fn images(&self) -> Result<Vec<Image>, Error> {
        let query = [("type", "system"), ("status", "available")];
        let images: Vec<WireImage> = self.list("/images", "images", &query).await?;
        Ok(images
            .into_iter()
            .filter(|image| image.deprecation.is_none())
            .filter_map(|image| {
                Some(Image { name: image.name?, description: image.description, architecture: image.architecture })
            })
            .collect())
    }

    pub async fn catalog(&self) -> Result<Catalog, Error> {
        let locations: Vec<WireLocation> = self.list("/locations", "locations", &[]).await?;
        let server_types = self.types().await?;
        Ok(Catalog {
            locations: locations
                .into_iter()
                .map(|one| Location { name: one.name, city: one.city, country: one.country })
                .collect(),
            server_types: server_types
                .into_iter()
                .map(|one| ServerType {
                    locations: one.offered(),
                    name: one.name,
                    cores: one.cores,
                    memory_gb: one.memory.to_string(),
                    disk_gb: one.disk,
                    architecture: one.architecture,
                })
                .filter(|one| !one.locations.is_empty())
                .collect(),
            images: self.images().await?,
        })
    }

    /// The currency, the price of the server and of its IPv4 address, read now.
    pub async fn quote(&self, order: &Order) -> Result<(String, Price, Price), Refusal> {
        let types = self.types().await?;
        let chosen = types
            .iter()
            .find(|one| one.name == order.server_type && one.offered().contains(&order.location))
            .ok_or(Refusal::Unavailable)?;
        let images = self.images().await?;
        if !images.iter().any(|one| one.name == order.image && one.architecture == chosen.architecture) {
            return Err(Refusal::Unavailable);
        }
        let pricing: Pricing = self.field("/pricing", "pricing").await?;
        let server = price(&chosen.prices, &order.location).ok_or(Refusal::Unavailable)?;
        let ipv4 = pricing
            .primary_ips
            .iter()
            .find(|one| one.r#type == "ipv4")
            .and_then(|one| price(&one.prices, &order.location))
            .ok_or(Refusal::Unreadable)?;
        Ok((pricing.currency, server, ipv4))
    }

    async fn find_key(&self, line: &str) -> Result<Option<u64>, Error> {
        let kept: Vec<WireKey> = self.list("/ssh_keys", "ssh_keys", &[]).await?;
        Ok(kept.into_iter().find(|key| keys::body(&key.public_key) == keys::body(line)).map(|key| key.id))
    }

    /// The id of this public key in the project, adding it when it is not there.
    pub async fn ensure_key(&self, line: &str, name: &str) -> Result<u64, Refusal> {
        if let Some(id) = self.find_key(line).await? {
            return Ok(id);
        }
        let body = json!({ "name": name, "public_key": line });
        let added: Result<Value, Error> = self.call(Method::POST, "/ssh_keys", &[], Some(body)).await;
        match added {
            Ok(reply) => reply["ssh_key"]["id"].as_u64().ok_or(Refusal::Unreadable),
            // It may be there after all; looking again costs nothing.
            Err(error) => self.find_key(line).await?.ok_or(error.into()),
        }
    }

    /// Creates a server: one request, never repeated.
    pub async fn create(&self, order: &Order, key: u64, marker: &str) -> Result<Created, Error> {
        let body = json!({
            "name": order.name,
            "server_type": order.server_type,
            "location": order.location,
            "image": order.image,
            "ssh_keys": [key],
            "labels": { MARKER_LABEL: marker },
            "start_after_create": true,
        });
        self.call(Method::POST, "/servers", &[], Some(body)).await
    }

    pub async fn marked(&self, marker: &str) -> Result<Option<WireServer>, Error> {
        let selector = format!("{MARKER_LABEL}={marker}");
        let found: Vec<WireServer> = self.list("/servers", "servers", &[("label_selector", &selector)]).await?;
        Ok(found.into_iter().next())
    }

    /// The project's servers, and whether there are more than these.
    pub async fn servers(&self) -> Result<(Vec<WireServer>, bool), Error> {
        self.pages("/servers", "servers", &[], MAX_SERVER_PAGES).await
    }

    pub async fn server(&self, id: u64) -> Result<WireServer, Error> {
        self.field(&format!("/servers/{id}"), "server").await
    }

    pub async fn detail(&self, id: u64) -> Result<Detail, Error> {
        self.field(&format!("/servers/{id}"), "server").await
    }

    pub async fn primary_ip(&self, id: u64) -> Result<PrimaryAddress, Error> {
        self.field(&format!("/primary_ips/{id}"), "primary_ip").await
    }

    /// How many backups are bound to this server.
    pub async fn backups(&self, server: u64) -> Result<usize, Error> {
        let server = server.to_string();
        let query = [("type", "backup"), ("bound_to", server.as_str())];
        Ok(self.list::<Value>("/images", "images", &query).await?.len())
    }

    /// Deletes a server: one request, never repeated.
    pub async fn delete(&self, id: u64) -> Result<Action, Error> {
        let reply: Deleting = self.call(Method::DELETE, &format!("/servers/{id}"), &[], None).await?;
        Ok(reply.action)
    }

    /// Whether the API says there is no such server in this project.
    pub async fn gone(&self, id: u64) -> Result<bool, Error> {
        match self.server(id).await {
            Ok(_) => Ok(false),
            Err(Error::Refused(Refusal::Api(why))) if why.starts_with("not_found:") => Ok(true),
            Err(error) => Err(error),
        }
    }

    pub async fn action(&self, id: u64) -> Result<Action, Error> {
        self.field(&format!("/actions/{id}"), "action").await
    }

    /// Whether the token is accepted.
    pub async fn check_token(&self) -> Result<(), Error> {
        self.get::<Value>("/locations", &[("per_page", "1")]).await.map(drop)
    }
}
