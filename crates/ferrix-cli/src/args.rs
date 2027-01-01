//! The command line.

use ferrix_auth::Method;
use ferrix_core::NetworkConfig;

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
      --method <method>     auto, plain or scram (default: auto)
      --pin <fingerprint>   Accept exactly the certificate with this SHA-256 hash
      --ca <file>           Trust the certification authorities in this PEM file
      --require-pq          Connect only with hybrid post-quantum key exchange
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
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => return Ok(Request::Help),
            "-V" | "--version" => return Ok(Request::Version),
            "-n" | "--nick" => config.nick = value()?,
            "-a" | "--account" => config.account = value()?,
            "--method" => {
                config.method = match value()?.as_str() {
                    "auto" => Method::Auto,
                    "plain" => Method::Plain,
                    "scram" => Method::Scram,
                    other => return Err(format!("unknown method {other}")),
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
    fn mistakes_are_errors() {
        for line in ["", "--nick", "--what host", "host:port", "--pin 12 host", "--method md5 host"] {
            assert!(parse(line.split_whitespace().map(str::to_owned)).is_err(), "{line}");
        }
    }
}
