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
- **Certificates of one's own** are made here, and their key is only in the
  encrypted database and its backups. With them, no password is sent.
- **Proxies**: with one, everything of a network goes through it, names of
  servers, files and pictures included. If the proxy is gone, Ferrix waits; it
  never goes around it. Each network has a way of its own through Tor. Calls
  are off, because they would show the address of this device.
- **The lock** ends all connections, closes the database and forgets its key.
  It needs a passphrase, and can come by itself after some time.
- **The strict mode** turns off typing notices, the shared reading position,
  previews, pictures that load by themselves, search on the server, and the text
  in notifications.
- **Backups** are encrypted like the database, with a passphrase of their own.
  They hold passwords and private keys of certificates, but not the keys for
  encrypted messages: two devices with the same would break them.
- **Messages and passwords on the device** are in a database encrypted with
  SQLCipher. Its key is in the key store of the system, or comes from a
  passphrase.
- **Search** happens in that database. Servers that can search are asked as well,
  so they learn the words, unless it is turned off in the settings. They are
  never asked about bookmarks, mentions or kinds of files. Bookmarks, folders and
  silent conversations are known to this device only.
- **By itself, nothing else goes out.** There is no telemetry, and
  previews of links come from the server of the network alone.
- **Looking for newer versions** is off until the person turns it on. Then
  Ferrix asks GitHub once a day, through the proxy if there is one for
  everything. GitHub learns the address, and that somebody uses Ferrix.
- **Shared pictures and videos** lose their hidden details, such as the place
  and the camera, unless the person wants to keep them.
- **Fetched files** stay on the device up to a limit, each encrypted with a key
  that is in the database.
- **Pasted commands** need a second Enter, and a file that is a program is
  named as one when it is saved.
- **Encrypted messages** use the format of the web client of ferrixd: MLS with
  X-Wing (X25519 and ML-KEM-768), and signatures with Ed25519. Where encryption
  is on, nothing is sent without it; if it is not possible, the message stays
  here and says why. A changed key stops everything until the person accepts it.
  Each message has a key of its own that is deleted after its use. What was
  decrypted is in the database of the device, like all other messages.
- **Videos** are played by the multimedia part of Qt, which wants a file. Ferrix
  decrypts the video into a directory only the person can read, in memory where
  the system has one, and deletes it when the player closes. After a crash it
  can stay behind. Lists that lead to other addresses are not played.
- **Passkeys** on a security key, or in Windows, stay there. Those that Ferrix
  keeps itself are in the encrypted database, so they are as safe as the key or
  passphrase of it, and a backup holds them as well. To the server, Ferrix says
  that the person was checked; for its own passkeys, that means that the database
  was unlocked. Ferrix signs as `https://<domain of the server>` and only does
  so over TLS. What it keeps afterwards is a login token of the server, stored
  like a password; it is replaced at every start, and the old one is revoked.
- **The recovery code** of an account without a password is a random password
  that the server asks for. Ferrix shows it once and does not keep it.
- **Calls** use DTLS and SRTP like a browser. Calls between two people are also
  encrypted end to end if both programs can do it, and those in channels if they
  are started so; the code in the call shows whether somebody is in between.
  The camera and the microphone are only open in a call, or while its preview
  is. Which way a call takes is up to the server: if it only allows its relay,
  the others do not learn the address of this device.
- **The administration of a server** uses the rights the server gives, and no
  others. The operator password goes out only over TLS and is not kept; a restart
  or a shutdown asks for it again. Everything asks first and says whom it hits.
  After 15 minutes without use, Ferrix gives the rights back. Events of the
  server, which hold addresses of people, stay out of the database. Who logs in
  with a command of their own (`/raw OPER`) keeps the rights until they end them.
- **Pushes** on Android are off until the person turns them on. Each network
  has keys of its own; the server encrypts for them (RFC 8291), and only this
  device can read it. The push service, an app that the person chooses, learns
  that something comes, when, and how large it is. The keys are in a file of
  the app (`push.json`) outside of the encrypted database, because a push has to
  be read while the database is locked. Notifications show as much of it as the
  settings say. In the strict mode, there are no pushes.
- **On Android**, the key of the database is sealed with one in the key store of
  the device, and nothing of Ferrix goes into the backups of Google. If a finger
  or the face opens Ferrix, the key store keeps the passphrase and gives it out
  only after Android has recognized somebody; a new finger makes it useless.
- **Links from outside** (`irc://`) never do anything by themselves: Ferrix shows
  where they lead, and asks. They cannot turn off TLS.
- **Other programs** of the same person can ask a running Ferrix to come to the
  front or to show such a link, and nothing else. Those of other people cannot.
- **What servers send** is limited in size and number, and shown as text. Links
  open only for `http` and `https`.

## What it does not do

- **Not everything is encrypted end to end.** The operator of a server can read
  conversations without message encryption. Also with it, the server knows who
  writes when, where and how much, and sees typing notices, topics and profiles.
- **New devices see no older encrypted messages.** There is no backup of keys: if
  the last device of an account is lost, so are they.
- Passwords are wiped from memory in the Rust part, but pass through strings of
  Qt, which are not.
- Nothing protects against somebody who controls the device while Ferrix is
  open.
- SCRAM works only with passwords in ASCII.
- **Neither a proxy nor the strict mode makes anonymous.** Names, accounts and
  habits still tell who somebody is. Links open in the browser, which has its
  own way out.
- Exported messages are plain files that everybody can read who gets them.
- No outside party has reviewed the code.

Report problems as [SECURITY.md](../../SECURITY.md) says.
