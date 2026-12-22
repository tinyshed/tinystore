//! `tinystore serve`'s arguments, as the SDKs start it:
//!
//! ```text
//! tinystore serve --dir <dir> --local --log-file <dir>/server/serve.log [--idle 30000ms]   a sidecar
//! tinystore serve --dir <dir> --stdio [--clock 2026-10-09T12:00:00.000Z]                 a private child
//! tinystore serve <dir> [--durability os] [--keep-free 10GiB] [--self-metrics]           a person's server
//! tinystore serve <dir> --max-series 1000000                                               a store of many series
//! tinystore serve <dir> --encryption-key-file /run/secrets/tinystore.key                   its key kept apart
//! tinystore serve <dir> --listen tls://0.0.0.0:7443 --tls-cert c.pem --tls-key k.pem --tokens tokens
//! tinystore serve <dir> --listen tls://0.0.0.0:7443 … --max-connections 256                 at most 256 at once
//! tinystore serve <dir> --node-listen 0.0.0.0:7444 [--node-config node.toml]               a node other nodes copy
//! tinystore serve <dir> --from eu:7444 --from us:7444 [--node-config node.toml]            a node that copies
//! ```
//!
//! Every flag is named in `help::SERVE`, which `serve --help` prints.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tinystore::Durability;

use crate::help;
use crate::node_config::NodeConfig;
use crate::remote::Address;

/// How long a sidecar stays once its last client has gone, unless `--idle` says.
const SIDECAR_IDLE: Duration = Duration::from_secs(30);
/// The memory a remote server's engines hold at most, unless `--memory` says.
const REMOTE_MEMORY: u64 = 1 << 30;

#[derive(Debug, PartialEq)]
pub(crate) struct Serve {
    pub(crate) dir: PathBuf,
    pub(crate) transport: Transport,
    /// Where its lines go as JSON as well, `--log-file`.
    pub(crate) log: Option<PathBuf>,
    /// Only the banner, warnings and errors on the terminal.
    pub(crate) quiet: bool,
    /// How long the server stays with no client; for ever when `None`.
    pub(crate) idle: Option<Duration>,
    /// Where a private server's test clock starts; the system's clock when `None`.
    pub(crate) clock: Option<SystemTime>,
    /// Clients on other machines, beside the local ones.
    pub(crate) remote: Option<Remote>,
    /// The bytes the engines' work may hold at once.
    pub(crate) memory: Option<u64>,
    /// How far a commit of the store's files goes; each engine's own when `None`.
    pub(crate) durability: Option<Durability>,
    /// The disk the store keeps free; the store's own 1 GiB when `None`.
    pub(crate) keep_free: Option<u64>,
    /// The file of the store's encryption key; `encryption.key` of its directory,
    /// which the store makes, unless said.
    pub(crate) encryption_key_file: Option<PathBuf>,
    /// The files of the store's older keys, which open what they sealed.
    pub(crate) older_encryption_keys: Vec<PathBuf>,
    /// Measures the store into its own metrics.db, `--self-metrics`, the
    /// machine left out with `--no-system-metrics`.
    pub(crate) self_metrics: Option<tinystore::metrics::SelfMetrics>,
    /// The metrics series the store holds at most; the store's own 100,000
    /// when `None`.
    pub(crate) max_series: Option<u64>,
    /// The node the store is, when a node's flag says so.
    pub(crate) node: Option<Node>,
    /// The folders of this machine the server opens as directories, by name,
    /// `--directory movies=/mnt/media`: the only ones a token reaches.
    pub(crate) directories: BTreeMap<String, PathBuf>,
    /// The buckets the server keeps sets of files in, by the set's name,
    /// `--s3 spaces=s3.toml`: the only ones a token reaches.
    pub(crate) buckets: BTreeMap<String, tinystore::blobs::S3>,
}

/// What `--node-listen`, `--from` and `--node-config` say of the node the
/// store is.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Node {
    pub(crate) listen: Option<String>,
    pub(crate) from: Vec<String>,
    /// The file `--node-config` named, and what it holds.
    pub(crate) config: Option<(PathBuf, NodeConfig)>,
}

impl Node {
    /// The node's settings file, or its defaults when none was named.
    pub(crate) fn settings(&self) -> &NodeConfig {
        static NONE: std::sync::OnceLock<NodeConfig> = std::sync::OnceLock::new();
        self.config.as_ref().map_or_else(|| NONE.get_or_init(NodeConfig::default), |(_, config)| config)
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct Remote {
    pub(crate) address: Address,
    pub(crate) tokens: PathBuf,
    /// The certificate chain and key a `tls://` address answers with, PEM.
    pub(crate) tls: Option<(PathBuf, PathBuf)>,
    /// The connections the address takes at once, a next one refused
    /// `limit`; as many as come when `None`.
    pub(crate) max_connections: Option<usize>,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Transport {
    /// One client, the parent, on stdin and stdout.
    Stdio,
    /// A local socket or named pipe that `SERVE` names; a sidecar is one its
    /// clients started, which a client of a newer release may replace.
    Local { sidecar: bool },
}

pub(crate) fn serve(args: &[String]) -> Result<Serve, String> {
    let given = Given::parse(args)?;
    let dir = given.dir.ok_or("a store's directory: tinystore serve <dir>")?;
    let transport = match (given.stdio, given.local) {
        (true, true) => return Err("--stdio or --local, not both".to_owned()),
        (true, false) => Transport::Stdio,
        (false, sidecar) => Transport::Local { sidecar },
    };
    if given.clock.is_some() && transport != Transport::Stdio {
        return Err("--clock is a private server's: --stdio".to_owned());
    }
    let remote = match given.listen {
        None if given.cert.is_some() || given.key.is_some() || given.tokens.is_some() => {
            return Err("--tls-cert, --tls-key and --tokens are --listen's".to_owned());
        }
        None if given.max_connections.is_some() => {
            return Err(
                "--max-connections bounds --listen's connections, and this machine's are not counted".to_owned()
            );
        }
        None => None,
        Some(_) if transport == Transport::Stdio => return Err("--listen or --stdio, not both".to_owned()),
        Some(address) => {
            let remote = remote(address, given.tokens, given.cert, given.key)?;
            Some(Remote { max_connections: given.max_connections, ..remote })
        }
    };
    let memory = given.memory.or(remote.as_ref().map(|_| REMOTE_MEMORY));
    let idle = match (given.idle, &transport) {
        (Some(Duration::ZERO), _) => None,
        (Some(idle), _) => Some(idle),
        (None, Transport::Local { sidecar: true }) => Some(SIDECAR_IDLE),
        (None, _) => None,
    };
    let mut node = given.node;
    if let Some(file) = given.node_config {
        node.config = Some((file.clone(), NodeConfig::read(&file)?));
    }
    let node = (node.listen.is_some() || !node.from.is_empty() || node.config.is_some()).then_some(node);
    if let Some(node) = &node {
        refuse_an_unreachable_catalog(node)?;
    }
    let (log, quiet, clock, durability) = (given.log, given.quiet, given.clock, given.durability);
    if given.no_system_metrics && !given.self_metrics {
        return Err("--no-system-metrics leaves the machine out of the store's own metrics: --self-metrics".to_owned());
    }
    let self_metrics =
        given.self_metrics.then_some(tinystore::metrics::SelfMetrics { system: !given.no_system_metrics });
    let (keep_free, encryption_key_file, max_series) = (given.keep_free, given.encryption_key_file, given.max_series);
    let (older_encryption_keys, directories) = (given.older_encryption_keys, given.directories);
    Ok(Serve {
        dir,
        transport,
        log,
        quiet,
        idle,
        clock,
        remote,
        memory,
        durability,
        keep_free,
        encryption_key_file,
        older_encryption_keys,
        self_metrics,
        max_series,
        node,
        directories,
        buckets: given.buckets,
    })
}

/// `serve`'s flags as they were given, before what they say together is checked.
#[derive(Default)]
struct Given {
    dir: Option<PathBuf>,
    stdio: bool,
    local: bool,
    quiet: bool,
    log: Option<PathBuf>,
    idle: Option<Duration>,
    clock: Option<SystemTime>,
    listen: Option<Address>,
    cert: Option<PathBuf>,
    key: Option<PathBuf>,
    tokens: Option<PathBuf>,
    memory: Option<u64>,
    durability: Option<Durability>,
    keep_free: Option<u64>,
    encryption_key_file: Option<PathBuf>,
    older_encryption_keys: Vec<PathBuf>,
    self_metrics: bool,
    no_system_metrics: bool,
    max_series: Option<u64>,
    max_connections: Option<usize>,
    node: Node,
    node_config: Option<PathBuf>,
    directories: BTreeMap<String, PathBuf>,
    buckets: BTreeMap<String, tinystore::blobs::S3>,
}

impl Given {
    fn parse(args: &[String]) -> Result<Given, String> {
        let mut given = Given::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = |flag: &str| args.next().cloned().ok_or_else(|| format!("{flag} takes a value"));
            match arg.as_str() {
                "--dir" => given.dir = Some(PathBuf::from(value("--dir")?)),
                "--stdio" => given.stdio = true,
                "--local" => given.local = true,
                "--log-file" => given.log = Some(PathBuf::from(value("--log-file")?)),
                "--quiet" => given.quiet = true,
                "--idle" => given.idle = Some(span(&value("--idle")?)?),
                "--clock" => given.clock = Some(time(&value("--clock")?)?),
                "--listen" => given.listen = Some(Address::parse(&value("--listen")?)?),
                "--tls-cert" => given.cert = Some(PathBuf::from(value("--tls-cert")?)),
                "--tls-key" => given.key = Some(PathBuf::from(value("--tls-key")?)),
                "--tokens" => given.tokens = Some(PathBuf::from(value("--tokens")?)),
                "--memory" => given.memory = Some(size(&value("--memory")?)?),
                "--keep-free" => given.keep_free = Some(size(&value("--keep-free")?)?),
                "--encryption-key-file" => {
                    given.encryption_key_file = Some(PathBuf::from(value("--encryption-key-file")?));
                }
                "--older-encryption-key" => {
                    given.older_encryption_keys.push(PathBuf::from(value("--older-encryption-key")?));
                }
                "--self-metrics" => given.self_metrics = true,
                "--no-system-metrics" => given.no_system_metrics = true,
                "--max-series" => {
                    let count = value("--max-series")?;
                    let most = count.parse::<u64>().ok().filter(|most| *most > 0);
                    given.max_series = Some(most.ok_or_else(|| format!("--max-series {count}: a count above 0"))?);
                }
                "--max-connections" => {
                    let count = value("--max-connections")?;
                    let most = count.parse::<usize>().ok().filter(|most| *most > 0);
                    let most = most.ok_or_else(|| format!("--max-connections {count}: a count above 0"))?;
                    given.max_connections = Some(most);
                }
                "--node-listen" => given.node.listen = Some(value("--node-listen")?),
                "--from" => given.node.from.push(value("--from")?),
                "--node-config" => given.node_config = Some(PathBuf::from(value("--node-config")?)),
                "--directory" => {
                    let (name, path) = directory(&value("--directory")?)?;
                    if given.directories.insert(name.clone(), path).is_some() {
                        return Err(format!("--directory {name} given twice"));
                    }
                }
                "--s3" => {
                    let given_as = value("--s3")?;
                    let (name, file) =
                        given_as.split_once('=').ok_or_else(|| format!("--s3 {given_as}: <set>=<file.toml>"))?;
                    let bucket = crate::bucket::read(std::path::Path::new(file))?;
                    if given.buckets.insert(name.to_owned(), bucket).is_some() {
                        return Err(format!("--s3 {name} given twice"));
                    }
                }
                "--durability" => {
                    let word = value("--durability")?;
                    let durability =
                        word.parse::<Durability>().map_err(|_| format!("--durability {word}: full or os"))?;
                    given.durability = Some(durability);
                }
                flag if flag.starts_with("--") => {
                    return Err(format!("no flag {flag}{}", crate::meant(flag, &flags())));
                }
                _ if given.dir.is_none() => given.dir = Some(PathBuf::from(arg)),
                _ => return Err(format!("one directory, not {arg} too")),
            }
        }
        Ok(given)
    }
}

/// Every flag `serve` takes, for a misspelt one's nearest.
fn flags() -> Vec<&'static str> {
    help::SERVE.flags.iter().map(|flag| flag.name).chain(["--dir"]).collect()
}

/// A node's settings that cannot work together: files copied from no node,
/// and a catalog's home on every address that does not say which other nodes
/// reach it at, which would tell them 0.0.0.0.
fn refuse_an_unreachable_catalog(node: &Node) -> Result<(), String> {
    let settings = node.settings();
    let everywhere = node.listen.as_deref().is_some_and(|listen| {
        let host = listen.rsplit_once(':').map_or(listen, |(host, _)| host);
        matches!(host, "0.0.0.0" | "[::]" | "::")
    });
    if settings.files.is_some() && node.from.is_empty() {
        return Err("files in the node's config names what a node copies: --from".to_owned());
    }
    if everywhere && settings.catalog && settings.advertise.is_none() {
        return Err("a catalog's home listening on every address needs advertise in its node config: where other \
                    nodes reach it"
            .to_owned());
    }
    Ok(())
}

fn remote(
    address: Address,
    tokens: Option<PathBuf>,
    cert: Option<PathBuf>,
    key: Option<PathBuf>,
) -> Result<Remote, String> {
    let tokens = tokens.ok_or("--listen needs --tokens: a remote client is admitted by its token")?;
    let tls = match (address.tls, cert, key) {
        (true, Some(cert), Some(key)) => Some((cert, key)),
        (true, ..) => return Err("a tls:// address needs --tls-cert and --tls-key".to_owned()),
        (false, None, None) => None,
        (false, ..) => return Err("--tls-cert and --tls-key are a tls:// address's".to_owned()),
    };
    Ok(Remote { address, tokens, tls, max_connections: None })
}

/// A size as `--memory` takes it: bytes, or a number and KiB, MiB or GiB.
///
/// ```text
/// 1GiB → 1,073,741,824     512MiB → 536,870,912     4096 → 4,096
/// ```
pub(crate) fn size(text: &str) -> Result<u64, String> {
    let digits = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
    let (number, unit) = text.split_at(digits);
    let number: u64 = number.parse().map_err(|_| format!("the size {text}: as 1GiB or 512MiB"))?;
    let unit = match unit {
        "" | "B" => 1,
        "KiB" => 1 << 10,
        "MiB" => 1 << 20,
        "GiB" => 1 << 30,
        _ => return Err(format!("the size {text}: a unit of KiB, MiB or GiB")),
    };
    number.checked_mul(unit).ok_or_else(|| format!("the size {text}: past what a u64 holds"))
}

/// A span as `--idle` takes it: a number and its unit, `0` for ever.
///
/// ```text
/// 30000ms → 30 s     30s → 30 s     5m → 300 s     0 → for ever
/// ```
pub(crate) fn span(text: &str) -> Result<Duration, String> {
    let digits = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
    let (number, unit) = text.split_at(digits);
    let number: u64 = number.parse().map_err(|_| format!("the span {text}: a number and a unit, as 30s"))?;
    let millis = match unit {
        "ms" => 1,
        "s" => 1_000,
        "m" => 60_000,
        "h" => 3_600_000,
        "" if number == 0 => 0,
        _ => return Err(format!("the span {text}: a unit of ms, s, m or h")),
    };
    let millis = number.checked_mul(millis).ok_or_else(|| format!("the span {text}: past what a u64 holds"))?;
    Ok(Duration::from_millis(millis))
}

/// A time as JavaScript's `toISOString` writes it, in UTC.
///
/// ```text
/// 2026-10-09T12:00:00.000Z → 1,791,547,200,000 ms     2026-10-09T12:00:00Z → the same
/// ```
fn time(text: &str) -> Result<SystemTime, String> {
    let refused = || format!("the time {text}: as 2026-10-09T12:00:00.000Z");
    let (date, rest) = text.split_once('T').ok_or_else(refused)?;
    let clock = rest.strip_suffix('Z').ok_or_else(refused)?;
    let (clock, fraction) = clock.split_once('.').unwrap_or((clock, "0"));
    let number = |part: &str| part.parse::<i64>().map_err(|_| refused());
    let day: Vec<i64> = date.split('-').map(number).collect::<Result<_, _>>()?;
    let hms: Vec<i64> = clock.split(':').map(number).collect::<Result<_, _>>()?;
    let (&[year, month, day], &[hour, minute, second]) = (&day[..], &hms[..]) else {
        return Err(refused());
    };
    // A byte slice of a fraction that is not digits could cut a character.
    // Each field within its range, so that no product below can overflow.
    let ranged = (0..=9999).contains(&year)
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && (0..=23).contains(&hour)
        && (0..=59).contains(&minute)
        && (0..=60).contains(&second);
    if !ranged || !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(refused());
    }
    let millis = format!("{fraction:0<3}")[..3].parse::<i64>().map_err(|_| refused())?;
    let seconds = days_from_civil(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second;
    let unix = u64::try_from(seconds * 1_000 + millis).map_err(|_| refused())?;
    Ok(UNIX_EPOCH + Duration::from_millis(unix))
}

/// The days from 1970-01-01 to a date of the proleptic Gregorian calendar,
/// Howard Hinnant's `days_from_civil`.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let of_cycle = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    era * 146_097 + of_cycle - 719_468
}

/// `--directory`'s `name=path`: a directory's name and its folder on this machine.
fn directory(given: &str) -> Result<(String, PathBuf), String> {
    let refused = || format!("--directory {given}: name=path, as movies=/mnt/media");
    let (name, path) = given.split_once('=').ok_or_else(refused)?;
    if name.is_empty() || path.is_empty() {
        return Err(refused());
    }
    Ok((name.to_owned(), PathBuf::from(path)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }

    // contract: CLI-02
    #[test]
    fn a_misspelt_flag_is_told_its_nearest_and_every_flag_named_is_one() {
        assert_eq!(serve(&args("--dri d")).unwrap_err(), "no flag --dri; did you mean --dir?");
        assert_eq!(
            serve(&args("d --encryption-keyfile k")).unwrap_err(),
            "no flag --encryption-keyfile; did you mean --encryption-key-file?"
        );
        assert_eq!(serve(&args("d --verbose")).unwrap_err(), "no flag --verbose");
        assert_eq!(serve(&args("d --node-confg x")).unwrap_err(), "no flag --node-confg; did you mean --node-config?");
        for flag in flags() {
            let refused = serve(&args(&format!("d {flag} 1"))).err().unwrap_or_default();
            assert!(!refused.starts_with("no flag"), "{flag}: {refused}");
        }
    }

    #[test]
    fn the_encryption_key_is_the_stores_own_file_unless_one_is_named() {
        assert_eq!(serve(&args("d")).unwrap().encryption_key_file, None);
        let named = serve(&args("d --encryption-key-file /run/secrets/tinystore.key")).unwrap();
        assert_eq!(named.encryption_key_file, Some(PathBuf::from("/run/secrets/tinystore.key")));
        assert_eq!(serve(&args("d --encryption-key-file")).unwrap_err(), "--encryption-key-file takes a value");
    }

    #[test]
    fn durability_is_full_or_os_and_each_engines_own_unless_said() {
        assert_eq!(serve(&args("d")).unwrap().durability, None);
        assert_eq!(serve(&args("d --durability os")).unwrap().durability, Some(Durability::Os));
        assert_eq!(serve(&args("--dir d --stdio --durability full")).unwrap().durability, Some(Durability::Full));
        assert_eq!(serve(&args("d --durability fast")).unwrap_err(), "--durability fast: full or os");
    }

    #[test]
    fn the_series_a_store_holds_are_the_stores_own_unless_said() {
        assert_eq!(serve(&args("d")).unwrap().max_series, None);
        assert_eq!(serve(&args("d --max-series 1000000")).unwrap().max_series, Some(1_000_000));
        let listen = "d --listen tcp://0.0.0.0:7443 --tokens t";
        let bound =
            |more: &str| serve(&args(&format!("{listen} {more}"))).map(|serve| serve.remote.unwrap().max_connections);
        assert_eq!(bound(""), Ok(None), "no bound unless given");
        assert_eq!(bound("--max-connections 256"), Ok(Some(256)));
        assert!(bound("--max-connections 0").unwrap_err().contains("a count above 0"));
        assert!(serve(&args("d --max-connections 2")).unwrap_err().contains("--listen's"));
        assert_eq!(serve(&args("d --max-series 0")).unwrap_err(), "--max-series 0: a count above 0");
        assert_eq!(serve(&args("d --max-series many")).unwrap_err(), "--max-series many: a count above 0");
        let given = serve(&args("d --directory movies=/mnt/media --directory photos=/mnt/photos")).unwrap();
        assert_eq!(given.directories.get("movies"), Some(&PathBuf::from("/mnt/media")));
        assert_eq!(given.directories.len(), 2);
        assert_eq!(
            serve(&args("d --directory movies")).unwrap_err(),
            "--directory movies: name=path, as movies=/mnt/media"
        );
        assert_eq!(serve(&args("d --directory a=/x --directory a=/y")).unwrap_err(), "--directory a given twice");
    }

    #[test]
    fn the_disk_a_store_keeps_free_is_the_stores_own_unless_said() {
        assert_eq!(serve(&args("d")).unwrap().keep_free, None);
        assert_eq!(serve(&args("d")).unwrap().self_metrics, None, "a store measures itself only when asked");
        let measured = tinystore::metrics::SelfMetrics { system: true };
        assert_eq!(serve(&args("d --self-metrics")).unwrap().self_metrics, Some(measured));
        let alone = serve(&args("d --self-metrics --no-system-metrics")).unwrap().self_metrics;
        assert_eq!(alone, Some(tinystore::metrics::SelfMetrics { system: false }));
        assert!(serve(&args("d --no-system-metrics")).is_err(), "nothing to leave the machine out of");
        assert_eq!(serve(&args("d --keep-free 10GiB")).unwrap().keep_free, Some(10 << 30));
        assert_eq!(serve(&args("d --keep-free 0")).unwrap().keep_free, Some(0), "0 keeps none");
    }

    #[test]
    fn a_sidecar_stays_thirty_seconds_unless_told() {
        let sidecar = serve(&args("--dir d --local --log-file d/server/serve.log")).unwrap();
        assert_eq!(sidecar.transport, Transport::Local { sidecar: true });
        assert_eq!(sidecar.idle, Some(Duration::from_secs(30)));
        assert_eq!(serve(&args("--dir d --local --idle 1500ms")).unwrap().idle, Some(Duration::from_millis(1500)));
        assert_eq!(serve(&args("--dir d --local --idle 0ms")).unwrap().idle, None, "0 is for ever");
        let person = serve(&args("d")).unwrap();
        assert_eq!((person.transport, person.idle), (Transport::Local { sidecar: false }, None));
    }

    #[test]
    fn a_clock_is_a_private_servers() {
        let private = serve(&args("--dir d --stdio --clock 2026-10-09T12:00:00.000Z")).unwrap();
        assert_eq!(private.clock, Some(UNIX_EPOCH + Duration::from_millis(1_791_547_200_000)));
        assert!(serve(&args("--dir d --local --clock 2026-10-09T12:00:00.000Z")).is_err());
        assert!(serve(&args("--dir d --stdio --local")).is_err());
        assert!(serve(&args("--stdio")).is_err(), "no directory");
    }

    #[test]
    fn a_remote_server_needs_its_tokens_and_a_tls_address_its_certificate() {
        let tls = serve(&args("d --listen tls://0.0.0.0:7443 --tls-cert c.pem --tls-key k.pem --tokens t")).unwrap();
        assert_eq!(tls.remote.unwrap().tls, Some((PathBuf::from("c.pem"), PathBuf::from("k.pem"))));
        assert_eq!(tls.memory, Some(1 << 30), "a remote server's engines hold a GiB at most");
        assert!(serve(&args("d --listen tls://0.0.0.0:7443 --tokens t")).is_err(), "no certificate");
        assert!(serve(&args("d --listen tcp://127.0.0.1:0")).is_err(), "no tokens");
        assert!(serve(&args("d --listen tcp://127.0.0.1:0 --tokens t --tls-key k.pem")).is_err());
        assert!(serve(&args("d --tokens t")).is_err(), "tokens without --listen");
        assert!(serve(&args("--dir d --stdio --listen tcp://127.0.0.1:0 --tokens t")).is_err());
        let sized = serve(&args("d --listen tcp://127.0.0.1:0 --tokens t --memory 512MiB")).unwrap();
        assert_eq!(sized.memory, Some(512 << 20));
    }

    #[test]
    fn a_node_is_its_flags_and_its_config_file() {
        assert_eq!(serve(&args("d")).unwrap().node, None);
        let node = serve(&args("d --node-listen 0.0.0.0:7444 --from eu:7444 --from us:7444")).unwrap().node.unwrap();
        assert_eq!((node.listen.as_deref(), node.from.len()), (Some("0.0.0.0:7444"), 2));
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("node.toml");
        std::fs::write(&config, "catalog = true\n").unwrap();
        let refused = serve(&args(&format!("d --node-listen 0.0.0.0:7444 --node-config {}", config.display())));
        assert!(refused.unwrap_err().contains("needs advertise"));
        std::fs::write(&config, "catalog = true\nadvertise = \"eu:7444\"\n").unwrap();
        let node = serve(&args(&format!("d --node-listen 0.0.0.0:7444 --node-config {}", config.display()))).unwrap();
        assert!(node.node.unwrap().settings().catalog);
        let alone = serve(&args(&format!("d --node-config {}", config.display()))).unwrap();
        assert!(alone.node.is_some(), "a config alone makes the store a node");
    }

    #[test]
    fn spans_and_times_read_as_the_sdks_write_them() {
        assert_eq!(span("30000ms").unwrap(), Duration::from_secs(30));
        assert_eq!(span("5m").unwrap(), Duration::from_secs(300));
        assert!(span("30").is_err(), "a unit");
        assert!(span("99999999999999999h").is_err(), "past what a u64 holds, not for ever");
        assert_eq!(time("1970-01-01T00:00:00Z").unwrap(), UNIX_EPOCH);
        assert_eq!(time("2000-03-01T00:00:00.5Z").unwrap(), UNIX_EPOCH + Duration::from_millis(951_868_800_500));
        assert!(time("2026-10-09 12:00:00").is_err());
        assert!(time("2026-10-09T12:00:00.ééZ").is_err(), "a fraction that is not digits");
        assert!(time("300000000000-10-09T12:00:00Z").is_err(), "a year past 9999");
        assert!(time("2026-10-09T99999999999999:00:00Z").is_err(), "an hour past 23");
    }
}
