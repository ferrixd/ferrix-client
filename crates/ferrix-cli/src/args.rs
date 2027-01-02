//! The command line.

use ferrix_auth::Method;
use ferrix_core::settings::{Proxy, ProxyKind};
use ferrix_core::{ClientCertificate, NetworkConfig};

pub(crate) const USAGE: &str = "\
Ferrix in the terminal. Nothing is saved on this device.

Usage: ferrix-cli [options] <host>[:<port>] [<channel>...]

Lines from the standard input are sent to the first channel; at its end, the
program waits until the server has confirmed them. Commands such as /join and
/msg work as in the app. What others write goes to the standard output.

Options:
  -n, --nick <nick>         The nickname (default: the account, or a guest name)
  -a, --account <name>      Log in with this account. The password is read from
                            the environment variable FERRIX_PASSWORD
      --method <method>     auto, plain, scram, external or token (default: auto).
                            With token, FERRIX_PASSWORD is an access token
      --cert <file>         Show the client certificate in this PEM file, and log
                            in with it unless there is another method
      --pin <fingerprint>   Accept exactly the certificate with this SHA-256 hash
      --ca <file>           Trust the certification authorities in this PEM file
      --require-pq          Connect only with hybrid post-quantum key exchange
      --proxy <host>:<port> Connect through this SOCKS5 proxy
      --tor <host>:<port>   Connect through Tor, mostly at 127.0.0.1:9050
      --plaintext           Connect without TLS. Everybody on the way can read
                            and change everything
  -h, --help                Show this text
  -V, --version             Show the version

FERRIX_LOG=debug shows what happens inside, without passwords or messages.
";

#[derive(Debug, Default)]
pub(crate) struct Args {
    pub(crate) config: NetworkConfig,
    pub(crate) channels: Vec<String>,
    pub(crate) require_pq: bool,
    pub(crate) certificate: Option<ClientCertificate>,
    pub(crate) proxy: Proxy,
}

/// What the command line asks for.
#[derive(Debug)]
pub(crate) enum Request {
    Run(Box<Args>),
    Help,
    Version,
}

pub(crate) fn parse(args: impl IntoIterator<Item = String>) -> Result<Request, String> {
    let mut out = Args::default();
    let config = &mut out.config;
    let mut host = None;
    let mut args = args.into_iter();
    let mut method = None;
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => return Ok(Request::Help),
            "-V" | "--version" => return Ok(Request::Version),
            "-n" | "--nick" => config.nick = value()?,
            "-a" | "--account" => config.account = value()?,
            "--method" => {
                method = Some(match value()?.as_str() {
                    "auto" => Method::Auto,
                    "plain" => Method::Plain,
                    "scram" => Method::Scram,
                    "external" => Method::External,
                    "token" => Method::Token,
                    other => return Err(format!("unknown method {other}")),
                });
            }
            "--cert" => {
                let file = value()?;
                let read = ClientCertificate::read(file.as_ref()).map_err(|e| format!("{file}: {e}"))?;
                out.certificate = Some(read);
            }
            "--proxy" | "--tor" => {
                let kind = if arg == "--tor" { ProxyKind::Tor } else { ProxyKind::Socks5 };
                out.proxy = Proxy { kind, address: value()?, ..Proxy::default() };
                if out.proxy.place().is_none() {
                    return Err(format!("{} is no host and port", out.proxy.address));
                }
            }
            "--pin" => config.pin = Some(value()?.parse()?),
            "--ca" => config.ca_file = Some(value()?.into()),
            "--require-pq" => out.require_pq = true,
            "--plaintext" => config.tls = false,
            _ if arg.starts_with('-') => return Err(format!("unknown option {arg}")),
            _ if host.is_none() => host = Some(arg),
            _ => out.channels.push(arg),
        }
    }
    let by_certificate = if out.certificate.is_some() { Method::External } else { Method::Auto };
    config.method = method.unwrap_or(by_certificate);
    let host = host.ok_or("the host is missing")?;
    let default_port = if config.tls { 6697 } else { 6667 };
    (config.host, config.port) = split_host(&host, default_port)?;
    if config.nick.is_empty() {
        config.nick =
            if config.account.is_empty() { "ferrix-guest".to_owned() } else { config.account.clone() };
    }
    Ok(Request::Run(Box::new(out)))
}

fn split_host(text: &str, default_port: u16) -> Result<(String, u16), String> {
    let (host, port) = match text.strip_prefix('[').and_then(|rest| rest.split_once(']')) {
        Some((host, rest)) => (host, rest.strip_prefix(':')),
        // More than one colon is an IPv6 address without a port.
        None => match text.split_once(':') {
            Some((host, port)) if !port.contains(':') => (host, Some(port)),
            _ => (text, None),
        },
    };
    let port = match port {
        Some(port) => port.parse().map_err(|_| format!("{port} is not a port"))?,
        None => default_port,
    };
    if host.is_empty() { Err("the host is missing".into()) } else { Ok((host.to_owned(), port)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(line: &str) -> Args {
        match parse(line.split(' ').map(str::to_owned)) {
            Ok(Request::Run(args)) => *args,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn reads_the_host_and_channels() {
        let args = run("-a alice irc.example.org #one #two");
        assert_eq!((args.config.host.as_str(), args.config.port), ("irc.example.org", 6697));
        assert_eq!(args.config.nick, "alice");
        assert_eq!(args.channels, ["#one", "#two"]);
        assert!(args.config.tls);
        let args = run("--plaintext [::1]:7000");
        assert_eq!((args.config.host.as_str(), args.config.port), ("::1", 7000));
        assert_eq!(run("--plaintext ::1").config.port, 6667);
    }

    #[test]
    fn reads_the_way_and_the_login() {
        let args = run("--tor 127.0.0.1:9050 --method token -a alice host");
        assert_eq!((args.proxy.kind, args.proxy.place()), (ProxyKind::Tor, Some(("127.0.0.1", 9050))));
        assert_eq!(args.config.method, Method::Token);
    }

    #[test]
    fn mistakes_are_errors() {
        for line in [
            "",
            "--nick",
            "--what host",
            "host:port",
            "--pin 12 host",
            "--method md5 host",
            "--tor here host",
        ] {
            assert!(parse(line.split_whitespace().map(str::to_owned)).is_err(), "{line}");
        }
    }
}
