# Architecture

```text
 QML (ui/)  ──requests──▶  bridge ──▶ Presenter ──Command──▶  Engine ──▶ servers
            ◀──rows, JSON──        ◀──         ◀──Update───          ──▶ database
```

| Crate | Task |
| ----- | ---- |
| `ferrix-irc` | Messages, capabilities, ISUPPORT, formatting. The only crate that knows `ferrix-protocol`, the parser of ferrixd |
| `ferrix-auth` | SASL |
| `ferrix-network` | Connections, TLS, and how long to wait before the next try |
| `ferrix-storage` | The encrypted database and the search in it |
| `ferrix-settings` | The settings of the person |
| `ferrix-files` | Encryption, transfer and pictures of files that are shared |
| `ferrix-e2ee` | Encrypted messages: keys, devices, trust, and groups of MLS |
| `ferrix-calls` | The signals, keys and connections of calls: WebRTC between two people, in a mesh, and with a LiveKit server |
| `ferrix-audio` | Plays sound, records voice messages, and is the ears and the mouth of calls |
| `ferrix-push` | Reads pushes of a server (RFC 8291) without the rest of Ferrix |
| `ferrix-android` | The way to Java and back, on Android |
| `ferrix-passkey` | Security keys with USB (CTAP 2) and the passkeys of Windows |
| `ferrix-video` | Camera, screen, and the coding of pictures with VP8 |
| `ferrix-core` | `Session`: what one connection means. `Engine`: runs all of them |
| `ferrix-cli` | A client for the command line |
| `ferrix-app` | The app |

## Decisions

**The session does no input or output.** `Session` takes lines and gives back
lines and changes. Every rule of the protocol can so be tested without a server
or a clock. The engine does the rest: sockets, timers and the database.

**The interface never waits.** The engine runs in its own thread. It sends
snapshots of what changed, at most one every few milliseconds however much
arrives. The presenter, in a second thread, turns them into the few rows that
are different. Only those cross into the thread of the interface.

**The presenter knows no Qt.** It can be tested without one. The bridge below
it is thin: a few properties with JSON, one list model and one method for
requests.

**The parser of ferrixd is pinned.** Its Rust API comes without a promise of
stability, so it is fixed to the commit of release 1.18.0 and wrapped by
`ferrix-irc`.

**Nobody looks at versions.** What a server can do comes from its capabilities
and ISUPPORT alone.

**Keys have a worker of their own.** Encrypting can wait for the server, so it
happens in a task for each network. The session decides who may read and what to
do with the result; the worker knows nothing about conversations. Everything it
needs is in the database, so nothing is lost when Ferrix ends at any moment.

**Sound and pictures go past the interface.** The engine hands coded frames to
the studio of the app, which runs the devices, decodes, and draws each picture
straight into its item in the window. The presenter only tells the studio what
to open, so a call that ends closes the microphone, whatever the window does.

**A message is never sent twice by itself.** If the connection is lost before
the server confirmed a message, its state is unknown. Ferrix looks for it in the
history after the next login. If it is not there, the person decides. What was
written without a connection never went out, so it is sent later by itself: for
channels after the join, by the same way as anything new, so that the decision
about encryption is made then and not before. What was not confirmed is in a
table of its own and comes back after a new start.

**The QML files are plain resources.** cxx-qt 0.10 would compile them against
the types of the build before. They are read when the app starts.
