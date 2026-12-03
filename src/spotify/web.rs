//! Spotify's data, asked for by the engine itself: the web player's GraphQL
//! (Pathfinder) and lyrics (spclient), with the headers the player signs its
//! own requests with. The bridge hands those over (`Message::Auth`); the
//! answers are normalized here into the shapes the app shows (`model`).
//!
//! Asking from Rust rather than from the page means data does not need the
//! page's JavaScript to run it, so it keeps loading while the browser is busy
//! or, later, gone.
//!
//! The persisted queries' hashes change as Spotify updates its player. They
//! come from the bridge (what the page sent), from a file kept from earlier
//! runs, and, when a query is not known, from the player's own scripts.

use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::{Arc, Mutex, RwLock, mpsc},
    time::{Duration, Instant},
};

use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{
    bridge::Command,
    model::{EngineError, ErrorCode},
};

/// The player's page: its scripts declare the queries' hashes.
const PLAYER_PAGE: &str = "https://open.spotify.com/";
const PATHFINDER: &str = "https://api-partner.spotify.com/pathfinder/v2/query";
const LYRICS: &str = "https://spclient.wg.spotify.com/color-lyrics/v2/track/";
/// Liked Songs' cover: the library reports it; the tracks query does not.
const LIKED_IMAGE: &str = "https://misc.scdn.co/liked-songs/liked-songs-640.png";
/// The headers of the player's requests worth sending with ours.
const KEEP: [&str; 5] = ["authorization", "client-token", "spotify-app-version", "app-platform", "accept-language"];
/// Scripts are read again at most this often when a query is not known.
const RESCAN_EVERY: Duration = Duration::from_secs(10 * 60);
/// How many pages of a long list are read at once.
const PAGE_BATCH: usize = 4;
/// At most this many entries of one list are read.
const MAX_ENTRIES: usize = 20_000;
/// How long the player's token is used after it last signed a request. Its
/// tokens last an hour; past this the player is asked for a new one.
const TOKEN_FRESH: Duration = Duration::from_secs(40 * 60);

/// How many threads ask Spotify for data. A few, kept: every thread the
/// allocator sees gets an arena of its own that it keeps, so a thread per
/// request costs tens of megabytes.
const DATA_THREADS: usize = 4;

type Job = Box<dyn FnOnce() + Send>;

/// Runs `job` on one of the data threads.
pub fn spawn(job: impl FnOnce() + Send + 'static) {
    static JOBS: std::sync::OnceLock<Mutex<mpsc::Sender<Job>>> = std::sync::OnceLock::new();
    let jobs = JOBS.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Job>();
        let rx = Arc::new(Mutex::new(rx));
        for i in 0..DATA_THREADS {
            let rx = rx.clone();
            let started = std::thread::Builder::new().name(format!("spotish-data-{i}")).spawn(move || {
                loop {
                    let job = rx.lock().unwrap().recv();
                    match job {
                        Ok(job) => {
                            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).is_err() {
                                log::error!("a data request panicked");
                            }
                            give_back_memory();
                        }
                        Err(_) => return,
                    }
                }
            });
            if let Err(e) = started {
                log::error!("could not start a data thread: {e}");
            }
        }
        Mutex::new(tx)
    });
    if jobs.lock().unwrap().send(Box::new(job)).is_err() {
        log::error!("the data threads are gone");
    }
}

/// Returns what an answer's parsing freed to the system: glibc keeps it in
/// the data thread's arena otherwise.
fn give_back_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim only releases free memory.
    unsafe {
        libc::malloc_trim(0);
    }
}

/// What the player signs its requests with, as the bridge reads it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Auth {
    /// The player's own headers (lower-case names): its token and the
    /// others in `KEEP`.
    pub headers: BTreeMap<String, String>,
    /// The page's user agent.
    pub user_agent: String,
    /// The listener's time zone (IANA), which the home page is shaped by.
    pub time_zone: String,
    /// The page's `sp_t` cookie (its device), which the home page wants.
    pub sp_t: String,
    /// Query hashes the page has used, by operation.
    pub ops: HashMap<String, String>,
}

impl Auth {
    fn token(&self) -> &str {
        self.headers.get("authorization").map(String::as_str).unwrap_or("")
    }
}

/// Spotify's data, asked for directly. Shared by the session's threads.
pub struct Web {
    agent: ureq::Agent,
    /// The player's headers, and when they were last seen.
    auth: RwLock<Option<(Arc<Auth>, Instant)>>,
    hashes: Mutex<Hashes>,
    /// One scan of the scripts at a time.
    scanning: Mutex<()>,
    /// Liked Songs' cover as the library last reported it.
    liked_image: Mutex<String>,
    file: Option<PathBuf>,
}

#[derive(Default)]
struct Hashes {
    ops: HashMap<String, String>,
    scanned: Option<Instant>,
}

impl Web {
    /// A client keeping its query hashes in `file` across runs.
    pub fn new(file: Option<PathBuf>) -> Web {
        let ops = file
            .as_ref()
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|b| serde_json::from_slice::<HashMap<String, String>>(&b).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|(op, hash)| is_op(op) && is_hash(hash))
            .collect();
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(30)))
            .http_status_as_error(false)
            .build()
            .into();
        Web {
            agent,
            auth: RwLock::new(None),
            hashes: Mutex::new(Hashes { ops, scanned: None }),
            scanning: Mutex::new(()),
            liked_image: Mutex::new(String::new()),
            file,
        }
    }

    /// Whether `command` is answered here rather than by the bridge.
    pub fn answers(command: &Command) -> bool {
        matches!(
            command,
            Command::Home
                | Command::Search(_)
                | Command::Playlist(_)
                | Command::Album(_)
                | Command::Artist(_)
                | Command::LikedSongs
                | Command::Library
                | Command::Me
                | Command::Lyrics(_)
        )
    }

    /// Takes the player's headers; returns whether requests could not be
    /// signed until now (so data that failed may load now).
    pub fn set_auth(&self, auth: Auth) -> bool {
        let learned: Vec<(String, String)> = auth
            .ops
            .iter()
            .filter(|(op, hash)| is_op(op) && is_hash(hash))
            .map(|(o, h)| (o.clone(), h.clone()))
            .collect();
        if !learned.is_empty() {
            let mut hashes = self.hashes.lock().unwrap();
            let before = hashes.ops.len();
            let mut changed = false;
            for (op, hash) in learned {
                if hashes.ops.get(&op) != Some(&hash) {
                    hashes.ops.insert(op, hash);
                    changed = true;
                }
            }
            if changed {
                log::debug!("web: {} query hashes from the player ({} before)", hashes.ops.len(), before);
                self.save(&hashes.ops);
            }
        }
        let before = self.has_auth();
        *self.auth.write().unwrap() = Some((Arc::new(Auth { ops: HashMap::new(), ..auth }), Instant::now()));
        !before && self.has_auth()
    }

    /// Forgets the player's headers (signed out, or turned down).
    pub fn clear_auth(&self) {
        *self.auth.write().unwrap() = None;
    }

    /// Whether requests can be signed now: the player has signed one with a
    /// token that should still be good.
    pub fn has_auth(&self) -> bool {
        self.auth.read().unwrap().as_ref().is_some_and(|(a, at)| !a.token().is_empty() && at.elapsed() < TOKEN_FRESH)
    }

    /// Answers a data command with the JSON the bridge would have answered.
    pub fn run(&self, command: &Command) -> Result<Value, EngineError> {
        let auth = self
            .auth
            .read()
            .unwrap()
            .as_ref()
            .map(|(a, _)| a.clone())
            .ok_or_else(|| fail("E_NO_AUTH", "the player has not signed its requests yet"))?;
        let ask = Ask { web: self, auth: &auth };
        match command {
            Command::Home => ask.home(),
            Command::Search(term) => ask.search(term),
            Command::Playlist(uri) => ask.playlist(uri),
            Command::Album(uri) => ask.album(uri),
            Command::Artist(uri) => ask.artist(uri),
            Command::LikedSongs => ask.liked_songs(),
            Command::Library => ask.library(),
            Command::Me => ask.me(),
            Command::Lyrics(uri) => ask.lyrics(uri),
            Command::Colors(url) => ask.colors(url),
            other => Err(EngineError::new(ErrorCode::Internal, format!("{} is the bridge's", other.name()))),
        }
    }

    fn save(&self, ops: &HashMap<String, String>) {
        let Some(file) = &self.file else { return };
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        match serde_json::to_vec_pretty(ops) {
            Ok(bytes) => {
                if let Err(e) = std::fs::write(file, bytes) {
                    log::warn!("web: could not keep the query hashes in {}: {e}", file.display());
                }
            }
            Err(e) => log::warn!("web: {e}"),
        }
    }

    fn known(&self, op: &str) -> Option<String> {
        self.hashes.lock().unwrap().ops.get(op).cloned()
    }

    fn forget(&self, op: &str, hash: &str) {
        let mut hashes = self.hashes.lock().unwrap();
        if hashes.ops.get(op).map(String::as_str) == Some(hash) {
            hashes.ops.remove(op);
        }
    }

    /// The hash of `op`: known, or read from the player's scripts (at most
    /// once every `RESCAN_EVERY`).
    fn hash(&self, op: &str, agent: &str) -> Result<String, EngineError> {
        if let Some(hash) = self.known(op) {
            return Ok(hash);
        }
        let _one = self.scanning.lock().unwrap();
        if let Some(hash) = self.known(op) {
            return Ok(hash); // a scan meanwhile found it
        }
        let due = self.hashes.lock().unwrap().scanned.is_none_or(|at| at.elapsed() >= RESCAN_EVERY);
        if !due {
            return Err(fail("E_UNKNOWN_QUERY", op));
        }
        self.hashes.lock().unwrap().scanned = Some(Instant::now());
        let found = scan_scripts(&self.agent, agent, op);
        let mut hashes = self.hashes.lock().unwrap();
        match found {
            Ok(found) => {
                log::info!("web: read {} query hashes from the player's scripts", found.len());
                hashes.ops.extend(found);
                self.save(&hashes.ops);
            }
            Err(e) => log::warn!("web: reading the player's scripts failed: {e}"),
        }
        hashes.ops.get(op).cloned().ok_or_else(|| fail("E_UNKNOWN_QUERY", op))
    }
}

/// One answer's requests, signed with one set of headers.
struct Ask<'a> {
    web: &'a Web,
    auth: &'a Auth,
}

impl Ask<'_> {
    fn signed(
        &self,
        request: ureq::RequestBuilder<ureq::typestate::WithBody>,
    ) -> ureq::RequestBuilder<ureq::typestate::WithBody> {
        let mut request = request;
        for name in KEEP {
            if let Some(value) = self.auth.headers.get(name) {
                request = request.header(name, value);
            }
        }
        if !self.auth.user_agent.is_empty() {
            request = request.header("user-agent", &self.auth.user_agent);
        }
        request.header("origin", "https://open.spotify.com").header("referer", "https://open.spotify.com/")
    }

    /// A persisted query's `data`; once more with a new hash when the
    /// service no longer knows the one used.
    fn gql(&self, op: &str, variables: Value) -> Result<Value, EngineError> {
        let mut retried = false;
        loop {
            let hash = self.web.hash(op, &self.auth.user_agent)?;
            let body = json!({
                "variables": variables,
                "operationName": op,
                "extensions": { "persistedQuery": { "version": 1, "sha256Hash": hash } },
            });
            let request = self
                .signed(self.web.agent.post(PATHFINDER))
                .header("content-type", "application/json;charset=UTF-8")
                .header("accept", "application/json");
            let (status, text) = read(request.send(body.to_string()), op)?;
            let json: Value = if status == 412 || status == 400 {
                serde_json::from_str(&text).unwrap_or(Value::Null)
            } else {
                http_status(op, status)?;
                serde_json::from_str(&text).map_err(|e| fail("E_SHAPE", &format!("{op}: {e}")))?
            };
            let errors = json["errors"].as_array().cloned().unwrap_or_default();
            let stale = status == 412
                || errors.iter().any(|e| {
                    let m = e["message"].as_str().unwrap_or("").to_ascii_lowercase();
                    m.contains("persistedquerynotfound") || m.contains("invalid query hash")
                });
            if stale {
                self.web.forget(op, &hash);
                if retried {
                    return Err(fail("E_UNKNOWN_QUERY", &format!("{op} (stale hash)")));
                }
                // Let a scan run now, whenever the last one was.
                self.web.hashes.lock().unwrap().scanned = None;
                retried = true;
                continue;
            }
            http_status(op, status)?;
            let data = &json["data"];
            if data.is_null() {
                if !errors.is_empty() {
                    let messages: Vec<&str> = errors.iter().filter_map(|e| e["message"].as_str()).collect();
                    return Err(fail("E_GRAPHQL", &format!("{op}: {}", messages.join("; "))));
                }
                log::warn!("web: unexpected shape of {op}: no data");
                return Err(fail("E_SHAPE", &format!("{op}.data")));
            }
            return Ok(data.clone());
        }
    }

    fn library(&self) -> Result<Value, EngineError> {
        let op = "libraryV3";
        let level = |folder: Option<&str>| -> Result<Vec<Value>, EngineError> {
            let data = self.gql(
                op,
                json!({
                    "filters": [], "order": null, "textFilter": "",
                    "features": ["LIKED_SONGS", "YOUR_EPISODES", "PRERELEASES"],
                    "limit": 200, "offset": 0, "flatten": false, "expandedFolders": [],
                    "folderUri": folder, "includeFoldersWhenFlattening": true,
                }),
            )?;
            Ok(need(op, &data, "me.libraryV3.items")?
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|e| e["item"]["data"].clone())
                .collect())
        };
        let items = library_tree(&level, &|d: &Value| {
            if d["__typename"] == "PseudoPlaylist" {
                let image = image_of(d);
                if !image.is_empty() {
                    *self.web.liked_image.lock().unwrap() = image.clone();
                }
                let uri = non_empty(str_of(d, "uri"), "spotify:collection:tracks");
                let count = d["count"].as_f64().unwrap_or(0.0);
                return Some(json!({
                    "uri": uri, "kind": "collection", "name": non_empty(str_of(d, "name"), "Liked Songs"),
                    "subtitle": format!("{count} songs"), "image": non_empty(&image, LIKED_IMAGE),
                }));
            }
            item(d)
        })?;
        Ok(json!({ "items": items }))
    }

    fn me(&self) -> Result<Value, EngineError> {
        let op = "profileAttributes";
        let data = self.gql(op, json!({}))?;
        let p = need(op, &data, "me.profile")?;
        let username = str_of(p, "username");
        let uri = str_of(p, "uri");
        let id = if !username.is_empty() {
            username.to_owned()
        } else if kind_of(uri) == "user" {
            id_of(uri).to_owned()
        } else {
            String::new()
        };
        if id.is_empty() {
            log::warn!("web: unexpected shape of {op}: no user id");
            return Err(fail("E_SHAPE", &format!("{op}.me.profile.username")));
        }
        let name = non_empty(str_of(p, "name"), username);
        Ok(
            json!({ "id": id, "name": name, "username": non_empty(username, &id), "image": pick_image(&p["avatar"]["sources"], 64) }),
        )
    }

    fn home(&self) -> Result<Value, EngineError> {
        let op = "home";
        let data = self.gql(
            op,
            json!({
                "includeHomeChapterVideoCards": false,
                "homeEndUserIntegration": "INTEGRATION_WEB_PLAYER",
                "includeEpisodeContentRatingsV2": false,
                "timeZone": self.auth.time_zone,
                "sp_t": self.auth.sp_t,
                "facet": "",
                "sectionItemsLimit": 12,
            }),
        )?;
        let sections: Vec<Value> = need(op, &data, "home.sectionContainer.sections.items")?
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter_map(|s| {
                let title =
                    non_empty(str_of(&s["data"]["title"], "transformedLabel"), str_of(&s["data"]["title"], "text"));
                let items: Vec<Value> =
                    list(&s["sectionItems"]["items"]).iter().filter_map(|i| item(unwrap(&i["content"]))).collect();
                (!title.is_empty() && !items.is_empty()).then(|| json!({ "title": title, "items": items }))
            })
            .collect();
        Ok(json!({ "greeting": str_of(&data["home"]["greeting"], "transformedLabel"), "sections": sections }))
    }

    fn search(&self, term: &str) -> Result<Value, EngineError> {
        let op = "searchDesktop";
        let data = self.gql(
            op,
            json!({
                "searchTerm": term, "offset": 0, "limit": 10, "numberOfTopResults": 5,
                "includeAudiobooks": false, "includeArtistHasConcertsField": false, "includePreReleases": true,
                "includeAlbumPreReleases": false, "includeLocalConcertsField": false, "includeAuthors": false,
                "includeEpisodeContentRatingsV2": false,
            }),
        )?;
        let s = need(op, &data, "searchV2")?;
        let items = |v: &Value| -> Vec<Value> { list(&v["items"]).iter().filter_map(|i| item(unwrap(i))).collect() };
        let tracks: Vec<Value> = list(&s["tracksV2"]["items"])
            .iter()
            .filter_map(|i| track(unwrap(if i["item"].is_null() { i } else { &i["item"] }), ""))
            .collect();
        Ok(
            json!({ "tracks": tracks, "artists": items(&s["artists"]), "albums": items(&s["albumsV2"]), "playlists": items(&s["playlists"]) }),
        )
    }

    fn playlist(&self, uri: &str) -> Result<Value, EngineError> {
        let op = "fetchPlaylist";
        let page = |offset: usize| {
            self.gql(op, json!({ "uri": uri, "offset": offset, "limit": 100, "enableWatchFeedEntrypoint": false }))
        };
        let data = page(0)?;
        missing_entity(op, &data["playlistV2"], uri)?;
        let p = need(op, &data, "playlistV2")?;
        let first = need(op, &data, "playlistV2.content.items")?.as_array().cloned().unwrap_or_default();
        let total = p["content"]["totalCount"].as_u64().unwrap_or(0) as usize;
        let rest = more_pages(first.len(), total, &|offset| {
            Ok(need(op, &page(offset)?, "playlistV2.content.items")?.as_array().cloned().unwrap_or_default())
        });
        let tracks: Vec<Value> = first
            .iter()
            .chain(rest.iter())
            .filter_map(|i| {
                let mut t = track(unwrap(&i["itemV2"]), str_of(i, "uid"))?;
                t["addedAt"] = json!(added_at(i));
                Some(t)
            })
            .collect();
        let owner = str_of(&p["ownerV2"]["data"], "name");
        let subtitle = if total > 0 { format!("{owner} · {total} songs") } else { owner.to_owned() };
        let count = if total > 0 { total } else { tracks.len() };
        Ok(json!({
            "header": { "uri": uri, "kind": "playlist", "name": str_of(p, "name"), "subtitle": subtitle, "image": image_of(p), "description": strip_tags(str_of(p, "description")) },
            "tracks": tracks,
            "releases": [],
            "total": count,
        }))
    }

    fn album(&self, uri: &str) -> Result<Value, EngineError> {
        let op = "getAlbum";
        let data = self.gql(op, json!({ "uri": uri, "locale": "", "offset": 0, "limit": 50 }))?;
        missing_entity(op, &data["albumUnion"], uri)?;
        let a = need(op, &data, "albumUnion")?;
        let entries =
            a["tracksV2"]["items"].as_array().or_else(|| a["tracks"]["items"].as_array()).cloned().ok_or_else(
                || {
                    log::warn!("web: unexpected shape of {op}: missing albumUnion.tracksV2.items");
                    fail("E_SHAPE", &format!("{op}.albumUnion.tracksV2.items"))
                },
            )?;
        let image = image_of(a);
        let name = str_of(a, "name");
        let tracks: Vec<Value> = entries
            .iter()
            .filter_map(|i| {
                let mut t = track(&i["track"], str_of(i, "uid"))?;
                t["album"] = json!(name);
                t["albumUri"] = json!(uri);
                if t["image"] == "" {
                    t["image"] = json!(image);
                }
                Some(t)
            })
            .collect();
        let year = match a["date"]["isoString"].as_str() {
            Some(iso) => iso.chars().take(4).collect(),
            None => scalar(&a["date"]["year"]),
        };
        let subtitle: Vec<String> = [artist_names(&a["artists"]), year, format!("{} songs", tracks.len())]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
        let total = a["tracksV2"]["totalCount"].as_u64().map(|n| n as usize).filter(|&n| n > 0).unwrap_or(tracks.len());
        Ok(json!({
            "header": { "uri": uri, "kind": "album", "name": name, "subtitle": subtitle.join(" · "), "image": image, "description": "" },
            "tracks": tracks,
            "releases": [],
            "total": total,
        }))
    }

    fn artist(&self, uri: &str) -> Result<Value, EngineError> {
        let op = "queryArtistOverview";
        let data = self.gql(op, json!({ "uri": uri, "locale": "", "includePrerelease": true }))?;
        missing_entity(op, &data["artistUnion"], uri)?;
        let a = need(op, &data, "artistUnion")?;
        need(op, &data, "artistUnion.profile")?;
        let d = &a["discography"];
        let tracks: Vec<Value> =
            list(&d["topTracks"]["items"]).iter().filter_map(|i| track(&i["track"], str_of(i, "uid"))).collect();
        let releases_list = if d["popularReleasesAlbums"]["items"].is_array() {
            &d["popularReleasesAlbums"]["items"]
        } else {
            &d["albums"]["items"]
        };
        let releases: Vec<Value> = list(releases_list)
            .iter()
            .filter_map(|r| {
                let first = &r["releases"]["items"][0];
                item(if first.is_null() { r } else { first })
            })
            .collect();
        let listeners = match a["stats"]["monthlyListeners"].as_u64() {
            Some(n) if n > 0 => format!("{} monthly listeners", thousands(n)),
            _ => String::new(),
        };
        let visual = image_of(&a["visuals"]);
        let image = if visual.is_empty() { pick_image(&a["visuals"]["avatarImage"]["sources"], 300) } else { visual };
        let total = tracks.len();
        Ok(json!({
            "header": { "uri": uri, "kind": "artist", "name": str_of(&a["profile"], "name"), "subtitle": listeners, "image": image, "description": "" },
            "tracks": tracks,
            "releases": releases,
            "total": total,
        }))
    }

    fn liked_songs(&self) -> Result<Value, EngineError> {
        let op = "fetchLibraryTracks";
        let page = |offset: usize| self.gql(op, json!({ "offset": offset, "limit": 100 }));
        let data = page(0)?;
        let t = need(op, &data, "me.library.tracks")?;
        let first = need(op, &data, "me.library.tracks.items")?.as_array().cloned().unwrap_or_default();
        let total = t["totalCount"].as_u64().unwrap_or(0) as usize;
        let rest = more_pages(first.len(), total, &|offset| {
            Ok(need(op, &page(offset)?, "me.library.tracks.items")?.as_array().cloned().unwrap_or_default())
        });
        let entries: Vec<Value> = first.into_iter().chain(rest).collect();
        let tracks = liked_tracks(&entries)?;
        let count = if total > 0 { total } else { tracks.len() };
        let image = self.web.liked_image.lock().unwrap().clone();
        Ok(json!({
            "header": { "uri": "spotify:collection:tracks", "kind": "collection", "name": "Liked Songs", "subtitle": format!("{count} songs"), "image": non_empty(&image, LIKED_IMAGE), "description": "" },
            "tracks": tracks,
            "releases": [],
            "total": count,
        }))
    }

    /// A cover's colour as Spotify extracted it, for when the page that
    /// also samples its palette is not running.
    fn colors(&self, image_url: &str) -> Result<Value, EngineError> {
        if image_url.is_empty() {
            return Ok(json!({ "hex": "", "palette": [] }));
        }
        let data = self.gql("fetchExtractedColors", json!({ "imageUris": [image_url] }))?;
        let c = &data["extractedColors"][0];
        let hex = non_empty(str_of(&c["colorDark"], "hex"), str_of(&c["colorRaw"], "hex"));
        let palette: Vec<&str> = if hex.is_empty() { vec![] } else { vec![hex] };
        Ok(json!({ "hex": hex, "palette": palette }))
    }

    fn lyrics(&self, track_uri: &str) -> Result<Value, EngineError> {
        let id = id_of(track_uri);
        if kind_of(track_uri) != "track" || id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Ok(lyrics_of(&Value::Null));
        }
        let url = format!("{LYRICS}{id}?format=json&vocalRemoval=false&market=from_token");
        let mut request = self.web.agent.get(&url).header("accept", "application/json");
        for name in KEEP {
            if let Some(value) = self.auth.headers.get(name) {
                request = request.header(name, value);
            }
        }
        if !self.auth.headers.contains_key("app-platform") {
            request = request.header("app-platform", "WebPlayer");
        }
        if !self.auth.user_agent.is_empty() {
            request = request.header("user-agent", &self.auth.user_agent);
        }
        let request =
            request.header("origin", "https://open.spotify.com").header("referer", "https://open.spotify.com/");
        let (status, text) = read(request.call(), "lyrics")?;
        if status == 404 || status == 204 {
            return Ok(lyrics_of(&Value::Null));
        }
        http_status("lyrics", status)?;
        let json: Value = serde_json::from_str(&text).map_err(|e| fail("E_SHAPE", &format!("lyrics: {e}")))?;
        Ok(lyrics_of(&json))
    }
}

// --- Requests -------------------------------------------------------------------

fn read(
    response: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    what: &str,
) -> Result<(u16, String), EngineError> {
    let mut response = response.map_err(|e| fail("E_NETWORK", &format!("{what}: {e}")))?;
    let status = response.status().as_u16();
    let text = response
        .body_mut()
        .with_config()
        .limit(64 * 1024 * 1024)
        .read_to_string()
        .map_err(|e| fail("E_NETWORK", &format!("{what}: {e}")))?;
    Ok((status, text))
}

fn http_status(what: &str, status: u16) -> Result<(), EngineError> {
    match status {
        200..=299 => Ok(()),
        401 => Err(fail("E_NO_AUTH", &format!("{what}: HTTP 401"))),
        _ => Err(fail("E_HTTP", &format!("{what}: HTTP {status}"))),
    }
}

/// An error as the bridge words it (`E_CODE: message`): a code the app does
/// not know stays in the message.
fn fail(code: &str, message: &str) -> EngineError {
    EngineError::parse(&format!("{code}: {message}"))
}

// --- The player's scripts -----------------------------------------------------

/// Reads the query hashes the player's scripts declare: its main script's,
/// then those of the scripts it loads as needed, until `wanted` is found.
fn scan_scripts(agent: &ureq::Agent, user_agent: &str, wanted: &str) -> Result<HashMap<String, String>, String> {
    let get = |url: &str| -> Result<String, String> {
        let mut request = agent.get(url);
        if !user_agent.is_empty() {
            request = request.header("user-agent", user_agent);
        }
        match read(request.call(), url) {
            Ok((200, text)) => Ok(text),
            Ok((status, _)) => Err(format!("{url}: HTTP {status}")),
            Err(e) => Err(e.to_string()),
        }
    };
    let page = get(PLAYER_PAGE)?;
    let main = script_sources(&page)
        .into_iter()
        .find(|src| file_name(src).starts_with("web-player."))
        .ok_or("the page names no web-player script")?;
    let main = absolute(PLAYER_PAGE, &main);
    let js = get(&main)?;
    let mut found = declared_hashes(&js);
    if found.contains_key(wanted) {
        return Ok(found);
    }
    let base = &main[..main.rfind('/').map_or(0, |i| i + 1)];
    let chunks: Vec<String> = chunk_files(&js).into_iter().map(|f| format!("{base}{f}")).collect();
    log::info!("web: {wanted} is not in the main script; reading up to {} more", chunks.len());
    // A few at a time, until it turns up.
    for batch in chunks.chunks(4) {
        let read: Vec<HashMap<String, String>> = std::thread::scope(|s| {
            let handles: Vec<_> =
                batch.iter().map(|url| s.spawn(move || get(url).map(|js| declared_hashes(&js)))).collect();
            handles.into_iter().filter_map(|h| h.join().ok().and_then(Result::ok)).collect()
        });
        for hashes in read {
            found.extend(hashes);
        }
        if found.contains_key(wanted) {
            break;
        }
    }
    Ok(found)
}

/// The `src` of a page's `<script>` tags.
fn script_sources(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(at) = rest.find("<script") {
        rest = &rest[at + 7..];
        let tag = &rest[..rest.find('>').unwrap_or(rest.len())];
        if let Some(src) = tag.find("src=\"") {
            let value = &tag[src + 5..];
            if let Some(end) = value.find('"') {
                out.push(value[..end].to_owned());
            }
        }
    }
    out
}

fn file_name(url: &str) -> &str {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    &path[path.rfind('/').map_or(0, |i| i + 1)..]
}

fn absolute(base: &str, src: &str) -> String {
    if src.starts_with("https://") || src.starts_with("http://") {
        src.to_owned()
    } else if let Some(rest) = src.strip_prefix("//") {
        format!("https://{rest}")
    } else {
        let origin = &base[..base[8..].find('/').map_or(base.len(), |i| i + 8)];
        format!("{origin}/{}", src.trim_start_matches('/'))
    }
}

/// The `"name","query"|"mutation","<sha256>"` declarations in a script.
fn declared_hashes(js: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for kind in ["\",\"query\",\"", "\",\"mutation\",\""] {
        let mut from = 0;
        while let Some(at) = js[from..].find(kind) {
            let at = from + at;
            from = at + kind.len();
            let before = &js[..at];
            let Some(open) = before.rfind('"') else {
                continue;
            };
            let name = &before[open + 1..];
            let hash = js.get(from..from + 64).unwrap_or("");
            if is_op(name) && is_hash(hash) && js[from + 64..].starts_with('"') {
                out.insert(name.to_owned(), hash.to_owned());
            }
        }
    }
    out
}

/// The files of the scripts a webpack bundle loads as needed, from its
/// chunk-URL function: `.u=e=>""+(({id:"name",…})[e]||e)+"."+({id:"hash",…})[e]+".js"`.
fn chunk_files(js: &str) -> Vec<String> {
    let Some(at) = js.find(".u=").and_then(|at| js[at..].find("=>\"\"+((").map(|i| at + i)) else {
        return Vec::new();
    };
    let objects = |from: usize| -> Option<(Vec<(String, String)>, usize)> {
        let open = from + js[from..].find("({")? + 2;
        let close = open + js[open..].find("})")?;
        let pairs = js[open..close]
            .split(',')
            .filter_map(|pair| {
                let (key, value) = pair.split_once(':')?;
                let value = value.trim().strip_prefix('"')?.strip_suffix('"')?;
                Some((key.trim().trim_matches('"').to_owned(), value.to_owned()))
            })
            .collect();
        Some((pairs, close + 2))
    };
    let Some((names, after)) = objects(at) else {
        return Vec::new();
    };
    let Some((hashes, _)) = objects(after) else {
        return Vec::new();
    };
    let names: HashMap<String, String> = names.into_iter().collect();
    let mut files: Vec<String> =
        hashes.into_iter().map(|(id, hash)| format!("{}.{hash}.js", names.get(&id).cloned().unwrap_or(id))).collect();
    // The routes (pages) hold most of the queries: read those first.
    files.sort_by_key(|f| !f.starts_with("xpui-routes"));
    files
}

fn is_op(name: &str) -> bool {
    !name.is_empty() && name.len() <= 80 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'))
}

// --- Normalizing what the queries answer -----------------------------------------
// Into the few shapes the app shows (src/spotify/model.rs): items and tracks.

fn str_of<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}

fn non_empty<'a>(a: &'a str, b: &'a str) -> &'a str {
    if a.is_empty() { b } else { a }
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}

/// A number or string as text ("" for anything else).
fn scalar(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn kind_of(uri: &str) -> &str {
    uri.split(':').nth(1).unwrap_or("")
}

fn id_of(uri: &str) -> &str {
    uri.split(':').nth(2).unwrap_or("")
}

fn dig<'a>(v: &'a Value, path: &str) -> &'a Value {
    path.split('.').fold(v, |v, k| &v[k])
}

/// The value at `path` of a query's `data`, or E_SHAPE when Spotify changed
/// its answer under us.
fn need<'a>(op: &str, data: &'a Value, path: &str) -> Result<&'a Value, EngineError> {
    let v = dig(data, path);
    if v.is_null() {
        log::warn!("web: unexpected shape of {op}: missing {path}");
        return Err(fail("E_SHAPE", &format!("{op}.{path}")));
    }
    Ok(v)
}

/// A `__typename` saying the entity does not exist (or is unavailable).
fn missing_entity(op: &str, entity: &Value, uri: &str) -> Result<(), EngineError> {
    let name = str_of(entity, "__typename");
    let missing = ["NotFound", "Unavailable", "GenericError", "RestrictedContent"]
        .iter()
        .any(|m| name.to_ascii_lowercase().contains(&m.to_ascii_lowercase()));
    if missing {
        return Err(EngineError::new(ErrorCode::NotFound, format!("{op} {uri} ({name})")));
    }
    Ok(())
}

fn pick_image(sources: &Value, prefer: u64) -> String {
    let mut sorted: Vec<&Value> = list(sources).iter().filter(|s| !str_of(s, "url").is_empty()).collect();
    sorted.sort_by_key(|s| s["width"].as_u64().unwrap_or(0));
    sorted
        .iter()
        .find(|s| s["width"].as_u64().unwrap_or(0) >= prefer)
        .or(sorted.last())
        .map(|s| str_of(s, "url").to_owned())
        .unwrap_or_default()
}

fn image_of(data: &Value) -> String {
    if data.is_null() {
        return String::new();
    }
    let c = ["coverArt", "images", "visuals", "avatar"]
        .iter()
        .map(|k| &data[*k])
        .find(|v| !v.is_null())
        .unwrap_or(&data["albumOfTrack"]["coverArt"]);
    if c["sources"].is_array() {
        return pick_image(&c["sources"], 300);
    }
    if c["items"][0]["sources"].is_array() {
        return pick_image(&c["items"][0]["sources"], 300);
    }
    if c["avatarImage"]["sources"].is_array() {
        return pick_image(&c["avatarImage"]["sources"], 300);
    }
    if data["visuals"]["avatarImage"]["sources"].is_array() {
        return pick_image(&data["visuals"]["avatarImage"]["sources"], 300);
    }
    if data["image"]["sources"].is_array() {
        return pick_image(&data["image"]["sources"], 300);
    }
    String::new()
}

fn artist_names(artists: &Value) -> String {
    list(&artists["items"])
        .iter()
        .map(|a| non_empty(str_of(&a["profile"], "name"), str_of(a, "name")))
        .filter(|n| !n.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

/// A wrapper's data (`data`, `item.data` or `itemV2.data`), or itself.
fn unwrap(w: &Value) -> &Value {
    for v in [&w["data"], &w["item"]["data"], &w["itemV2"]["data"]] {
        if !v.is_null() {
            return v;
        }
    }
    w
}

fn item(data: &Value) -> Option<Value> {
    let uri = str_of(data, "uri");
    if uri.is_empty() {
        return None;
    }
    let kind = kind_of(uri);
    let owner = str_of(&data["ownerV2"]["data"], "name");
    let subtitle = match kind {
        "playlist" if !owner.is_empty() => format!("Playlist · {owner}"),
        "playlist" | "collection" => "Playlist".to_owned(),
        "album" => {
            let kind = match str_of(data, "type") {
                "" => "Album".to_owned(),
                t => {
                    let mut chars = t.chars();
                    chars.next().map(|c| c.to_string() + &chars.as_str().to_lowercase()).unwrap_or_default()
                }
            };
            [kind, artist_names(&data["artists"])].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
        }
        "artist" => "Artist".to_owned(),
        "show" => format!("Podcast · {}", str_of(&data["publisher"], "name")),
        "track" => artist_names(&data["artists"]),
        _ => String::new(),
    };
    let name = non_empty(str_of(data, "name"), str_of(&data["profile"], "name"));
    Some(json!({ "uri": uri, "kind": kind, "name": name, "subtitle": subtitle, "image": image_of(data) }))
}

/// When an album came out: an ISO 8601 time, or its year, or "".
fn release_date(album: &Value) -> String {
    let d = &album["date"];
    match d["isoString"].as_str() {
        Some(iso) if !iso.is_empty() => iso.to_owned(),
        _ => scalar(&d["year"]),
    }
}

fn track(data: &Value, uid: &str) -> Option<Value> {
    let uri = str_of(data, "uri");
    if uri.is_empty() || kind_of(uri) != "track" {
        return None;
    }
    let album = &data["albumOfTrack"];
    let artists = if data["artists"].is_null() { &data["firstArtist"] } else { &data["artists"] };
    let duration = data["duration"]["totalMilliseconds"]
        .as_f64()
        .filter(|&d| d != 0.0)
        .or_else(|| data["trackDuration"]["totalMilliseconds"].as_f64())
        .unwrap_or(0.0);
    let image = image_of(if album.is_null() { data } else { album });
    Some(json!({
        "uri": uri,
        "uid": uid,
        "name": str_of(data, "name"),
        "artists": artist_names(artists),
        "album": str_of(album, "name"),
        "albumUri": str_of(album, "uri"),
        "image": image,
        "durationMs": duration,
        "explicit": data["contentRating"]["label"] == "EXPLICIT",
        "playable": data["playability"]["playable"] != false,
        "releaseDate": release_date(album),
    }))
}

/// When a playlist or Liked Songs entry was added (ISO 8601), or "".
fn added_at(entry: &Value) -> &str {
    str_of(&entry["addedAt"], "isoString")
}

/// A Liked Songs entry: its URI is on the wrapper (`_uri`), or in its data.
fn liked_track(entry: &Value) -> Option<Value> {
    let wrapper = &entry["track"];
    let data = unwrap(wrapper);
    let uid = str_of(entry, "uid");
    let uid_uri = if uid.starts_with("spotify:track:") { uid } else { "" };
    let uri = [str_of(data, "uri"), str_of(wrapper, "_uri"), str_of(&wrapper["data"], "uri"), uid_uri]
        .into_iter()
        .find(|u| !u.is_empty())?;
    let mut data = match data {
        Value::Object(map) => map.clone(),
        _ => Map::new(),
    };
    data.insert("uri".into(), json!(uri));
    let row = [str_of(wrapper, "_uri"), uid, uri].into_iter().find(|u| !u.is_empty()).unwrap_or(uri);
    let mut t = track(&Value::Object(data), row)?;
    t["addedAt"] = json!(added_at(entry));
    Some(t)
}

fn liked_tracks(entries: &[Value]) -> Result<Vec<Value>, EngineError> {
    let tracks: Vec<Value> = entries.iter().filter_map(liked_track).collect();
    if !entries.is_empty() && tracks.is_empty() {
        return Err(fail("E_SHAPE", "likedSongs.tracks"));
    }
    Ok(tracks)
}

/// A track's lyrics from Spotify's color-lyrics answer: whether its lines
/// are timed, each line's start and words (an instrumental break as "♪"),
/// and who provides them. No lyrics: no lines.
fn lyrics_of(json: &Value) -> Value {
    let l = &json["lyrics"];
    let Some(lines) = l["lines"].as_array() else {
        return json!({ "synced": false, "lines": [], "provider": "" });
    };
    let synced = l["syncType"] == "LINE_SYNCED";
    let mut out: Vec<Value> = lines
        .iter()
        .map(|line| {
            let start = if synced { scalar(&line["startTimeMs"]).parse::<f64>().unwrap_or(0.0) } else { 0.0 };
            let words = str_of(line, "words").trim();
            json!({ "startMs": start, "words": non_empty(words, "♪") })
        })
        .collect();
    if out.last().is_some_and(|l| l["words"] == "♪") {
        out.pop();
    }
    json!({ "synced": synced, "lines": out, "provider": non_empty(str_of(l, "providerDisplayName"), str_of(l, "provider")) })
}

/// The rest of a long list: the entries after the `loaded` ones of its first
/// page, up to `total`, read in pages of that same size, a few at a time and
/// in order. A page that fails or comes back empty ends the list there, so
/// what is returned is always a whole prefix.
fn more_pages(
    loaded: usize,
    total: usize,
    load: &(dyn Fn(usize) -> Result<Vec<Value>, EngineError> + Sync),
) -> Vec<Value> {
    let size = loaded;
    let end = total.min(MAX_ENTRIES);
    let mut out = Vec::new();
    if size == 0 {
        return out;
    }
    let mut start = loaded;
    while start < end {
        let offsets: Vec<usize> = (0..PAGE_BATCH).map(|k| start + k * size).filter(|&o| o < end).collect();
        let pages: Vec<Result<Vec<Value>, EngineError>> = std::thread::scope(|s| {
            let handles: Vec<_> = offsets.iter().map(|&o| s.spawn(move || load(o))).collect();
            handles
                .into_iter()
                .map(|h| h.join().unwrap_or_else(|_| Err(fail("E_INTERNAL", "a page panicked"))))
                .collect()
        });
        for page in pages {
            match page {
                Ok(items) if !items.is_empty() => out.extend(items),
                Ok(_) => {
                    log::warn!("web: list stopped at {} of {total}: an empty page", loaded + out.len());
                    return out;
                }
                Err(e) => {
                    log::warn!("web: list stopped at {} of {total}: {e}", loaded + out.len());
                    return out;
                }
            }
        }
        start += size * PAGE_BATCH;
    }
    if total > end {
        log::warn!("web: list cut at {end} of {total}");
    }
    out
}

fn is_folder(d: &Value) -> bool {
    d["__typename"] == "Folder" || str_of(d, "uri").contains(":folder:")
}

/// The library as Spotify's sidebar shows it: a flat list in tree order,
/// each entry with its `depth` and the `parent` folder it sits in. A folder
/// is followed by its own entries; one that fails to load stays, empty.
/// Loads one level of the library: the top (`None`) or a folder's.
type LoadLevel<'a> = dyn Fn(Option<&str>) -> Result<Vec<Value>, EngineError> + 'a;

fn library_tree(load: &LoadLevel<'_>, to_item: &dyn Fn(&Value) -> Option<Value>) -> Result<Vec<Value>, EngineError> {
    struct Walk<'a> {
        load: &'a LoadLevel<'a>,
        to_item: &'a dyn Fn(&Value) -> Option<Value>,
        folders: usize,
        out: Vec<Value>,
    }
    impl Walk<'_> {
        fn walk(&mut self, entries: &[Value], depth: u32, parent: &str) {
            for d in entries {
                if d.is_null() {
                    continue;
                }
                if is_folder(d) {
                    let uri = str_of(d, "uri");
                    if uri.is_empty() {
                        continue;
                    }
                    self.out.push(json!({ "uri": uri, "kind": "folder", "name": str_of(d, "name"), "subtitle": "Folder", "image": "", "depth": depth, "parent": parent }));
                    self.folders += 1;
                    if depth >= 16 || self.folders > 200 {
                        continue;
                    }
                    let children = (self.load)(Some(uri)).unwrap_or_else(|e| {
                        log::warn!("web: folder {uri} didn't load: {e}");
                        Vec::new()
                    });
                    self.walk(&children, depth + 1, uri);
                    continue;
                }
                if let Some(mut it) = (self.to_item)(d) {
                    it["depth"] = json!(depth);
                    it["parent"] = json!(parent);
                    self.out.push(it);
                }
            }
        }
    }
    let top = load(None)?;
    let mut w = Walk { load, to_item, folders: 0, out: Vec::new() };
    w.walk(&top, 0, "");
    Ok(w.out)
}

fn strip_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

/// 1234567 → "1,234,567" (as `toLocaleString` does in English).
fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_declared_hashes() {
        let h = "a".repeat(64);
        let js = format!(
            r#"x=new o.l2("home","query","{h}",null),y=new o.l2("addToLibrary","mutation","{h}",null),z="bad","query","{}""#,
            "z".repeat(64)
        );
        let found = declared_hashes(&js);
        assert_eq!(found.get("home"), Some(&h));
        assert_eq!(found.get("addToLibrary"), Some(&h));
        assert_eq!(found.len(), 2);
    }

    #[test]
    fn reads_the_chunk_files() {
        let js = r#"o.u=e=>""+(({12:"xpui-routes-search",7:"vendor"})[e]||e)+"."+({12:"944a9e4d",7:"01",99:"ab"})[e]+".js",o.x=1"#;
        assert_eq!(chunk_files(js), ["xpui-routes-search.944a9e4d.js", "vendor.01.js", "99.ab.js"]);
        assert!(chunk_files("nothing here").is_empty());
    }

    #[test]
    fn finds_the_main_script() {
        let html = r#"<script src="https://www.google.com/recaptcha.js"></script><script defer="" src="/cdn/build/web-player/web-player.fd85.js"></script>"#;
        let srcs = script_sources(html);
        let main = srcs.iter().find(|s| file_name(s).starts_with("web-player.")).unwrap();
        assert_eq!(absolute(PLAYER_PAGE, main), "https://open.spotify.com/cdn/build/web-player/web-player.fd85.js");
        assert_eq!(absolute(PLAYER_PAGE, "//cdn.example/x.js"), "https://cdn.example/x.js");
    }

    #[test]
    fn normalizes_items_and_tracks() {
        let album = json!({ "uri": "spotify:album:1", "name": "A", "type": "SINGLE", "artists": { "items": [{ "profile": { "name": "X" } }, { "profile": { "name": "Y" } }] },
            "coverArt": { "sources": [{ "url": "big", "width": 640 }, { "url": "small", "width": 64 }, { "url": "mid", "width": 300 }] } });
        assert_eq!(
            item(&album).unwrap(),
            json!({ "uri": "spotify:album:1", "kind": "album", "name": "A", "subtitle": "Single · X, Y", "image": "mid" })
        );
        let t = json!({ "uri": "spotify:track:9", "name": "T", "artists": { "items": [{ "profile": { "name": "X" } }] },
            "albumOfTrack": { "uri": "spotify:album:1", "name": "A", "date": { "year": 2001 }, "coverArt": { "sources": [{ "url": "c", "width": 300 }] } },
            "duration": { "totalMilliseconds": 1000 }, "contentRating": { "label": "EXPLICIT" }, "playability": { "playable": false } });
        let t = track(&t, "u").unwrap();
        assert_eq!(t["image"], "c");
        assert_eq!(t["explicit"], true);
        assert_eq!(t["playable"], false);
        assert_eq!(t["releaseDate"], "2001");
        assert!(track(&json!({ "uri": "spotify:episode:1" }), "").is_none());
    }

    #[test]
    fn liked_songs_map_from_uri_data_or_uid() {
        let entries = vec![
            json!({ "track": { "_uri": "spotify:track:a", "data": { "name": "A" } }, "addedAt": { "isoString": "2020" } }),
            json!({ "track": { "data": { "uri": "spotify:track:b", "name": "B" } } }),
            json!({ "uid": "spotify:track:c", "track": {} }),
        ];
        let t = liked_tracks(&entries).unwrap();
        assert_eq!(
            t.iter().map(|t| t["uri"].as_str().unwrap()).collect::<Vec<_>>(),
            ["spotify:track:a", "spotify:track:b", "spotify:track:c"]
        );
        assert_eq!(t[0]["addedAt"], "2020");
        assert_eq!(liked_tracks(&[json!({ "track": {} })]).unwrap_err().code, ErrorCode::Shape);
    }

    #[test]
    fn reads_lyrics() {
        let synced = json!({ "lyrics": { "syncType": "LINE_SYNCED", "provider": "p", "lines": [
            { "startTimeMs": "1000", "words": " Hi " }, { "startTimeMs": "2000", "words": "" } ] } });
        assert_eq!(
            lyrics_of(&synced),
            json!({ "synced": true, "lines": [{ "startMs": 1000.0, "words": "Hi" }], "provider": "p" })
        );
        assert_eq!(lyrics_of(&Value::Null)["lines"], json!([]));
    }

    #[test]
    fn more_pages_keeps_a_whole_prefix() {
        let pages = |o: usize| -> Result<Vec<Value>, EngineError> {
            if o >= 6 { Err(fail("E_HTTP", "500")) } else { Ok(vec![json!(o), json!(o + 1)]) }
        };
        assert_eq!(more_pages(2, 6, &pages), vec![json!(2), json!(3), json!(4), json!(5)]);
        assert_eq!(more_pages(2, 20, &pages).len(), 4, "stops at the failing page");
        assert!(more_pages(0, 20, &pages).is_empty());
    }

    #[test]
    fn library_tree_follows_folders() {
        let load = |folder: Option<&str>| -> Result<Vec<Value>, EngineError> {
            Ok(match folder {
                None => vec![
                    json!({ "__typename": "Folder", "uri": "spotify:user:u:folder:f", "name": "F" }),
                    json!({ "uri": "spotify:playlist:2" }),
                ],
                Some(_) => vec![json!({ "uri": "spotify:playlist:1" })],
            })
        };
        let out = library_tree(&load, &item).unwrap();
        let rows: Vec<(String, u64, String)> = out
            .iter()
            .map(|v| {
                (v["uri"].as_str().unwrap().into(), v["depth"].as_u64().unwrap(), v["parent"].as_str().unwrap().into())
            })
            .collect();
        assert_eq!(rows[0], ("spotify:user:u:folder:f".into(), 0, "".into()));
        assert_eq!(rows[1], ("spotify:playlist:1".into(), 1, "spotify:user:u:folder:f".into()));
        assert_eq!(rows[2], ("spotify:playlist:2".into(), 0, "".into()));
    }

    #[test]
    fn auth_learns_hashes_and_tells_a_new_token() {
        let web = Web::new(None);
        assert!(!web.has_auth());
        let h = "b".repeat(64);
        let auth = Auth {
            headers: [("authorization".to_owned(), "Bearer 1".to_owned())].into(),
            ops: [("home".to_owned(), h.clone()), ("bad op".to_owned(), h.clone())].into(),
            ..Auth::default()
        };
        assert!(web.set_auth(auth.clone()), "requests can be signed now");
        assert!(!web.set_auth(auth), "they could before");
        assert!(web.has_auth());
        assert_eq!(web.known("home"), Some(h));
        assert_eq!(web.known("bad op"), None);
        web.clear_auth();
        assert!(!web.has_auth());
    }

    #[test]
    fn formats_listeners() {
        assert_eq!(thousands(1234567), "1,234,567");
        assert_eq!(thousands(12), "12");
        assert_eq!(strip_tags("<a href=x>Hi</a> there"), "Hi there");
    }
}
