# Security and privacy

## What Ferrix does

- **Connections** use TLS 1.2 or 1.3, with hybrid post-quantum key exchange
  first. Plaintext has to be chosen, and no password is ever sent over it. If a
  server asks for TLS with STS, Ferrix moves to it before anything else.
- **Certificates** that cannot be verified end the connection before the login.
  The app then says why, and that no credentials were sent. Who confirms a
  certificate confirms that one only: if it changes, Ferrix asks again.
- **Logins**: with SCRAM the server never sees the password, and has to prove
  that it knows the account. Whoever set up a login is never connected without.
- **Messages and passwords on the device** are in a database encrypted with
  SQLCipher. Its key is in the key store of the system, or comes from a
  passphrase.
- **Nothing else goes out.** There is no telemetry, no search for updates, and
  no preview of links.
- **What servers send** is limited in size and number, and shown as text. Links
  open only for `http` and `https`.

## What it does not do

- There is **no end-to-end encryption** yet. The operator of a server can read
  what goes over it, and the app says so in its details on security.
- Passwords are wiped from memory in the Rust part, but pass through strings of
  Qt, which are not.
- Nothing protects against somebody who controls the device while Ferrix is
  open.
- SCRAM works only with passwords in ASCII.
- There is no support for proxies or Tor yet.
- No outside party has reviewed the code.

Report problems as [SECURITY.md](../../SECURITY.md) says.
