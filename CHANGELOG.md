# Changes

What is new for people who use Ferrix. The versions follow
[Semantic Versioning](https://semver.org).

## 1.0.1 (not released yet)

### On the phone

- A new design: the list of conversations shows who wrote what and when, with a
  field that finds conversations and messages, and a round button for new ones
- A conversation has the whole screen, and larger buttons to write, record and
  attach
- What can be done with a conversation, a network or a file comes from below, in
  reach of the thumb, and can be pushed away
- The pages for servers, calls and the profile are in order
- From the inbox, the way back leads to where one came from
- What is wrong with a connection or an upload can be read on a narrow screen

### Android

- The app is much smaller. There is one for each kind of processor:
  `arm64-v8a` is the one for phones
- The key Enter of a real keyboard also sends the word that is being written
- Pictures have the right colors on devices that cannot make smaller ones of them

## 1.0.0 (2027-01-02)

The first version: an IRC client for Linux, Windows, macOS, FreeBSD and Android,
made for [ferrixd](https://github.com/ferrixd/ferrixd) and useful with any other
server. It needs no account anywhere, sends nothing to those who make it, and
speaks German and English.

### Talking

- Replies, quotes, reactions, all emoji, forwarding, and deleting
- Text with Markdown, tables and colored code
- Files, pictures, videos and voice messages, with a gallery for each
  conversation; hidden details such as the place are taken out of photos
- Calls with sound, camera and shared screens, between two people and in
  channels
- Messages wait if there is no connection, also over a new start
- What was missed is loaded, and what was read is shared between devices

### Finding things again

- One inbox for all networks, with mentions, bookmarks and reminders
- Search on the device and on the server, with filters such as `from:` or
  `has:image`
- Favorites, folders, an archive and silent conversations

### Security and privacy

- Encryption from one end to the other for messages, files and calls, together
  with the web client of ferrixd
- TLS 1.3 with protection against quantum computers where the server has it
- Login with a passkey, a password, a client certificate or a central login
- An encrypted database, a lock with a passphrase, and encrypted backups
- Tor and SOCKS5, for everything or for single networks, and a strict mode that
  tells others as little as possible

### For those who look after a channel or a server

- Settings of channels, bans, and bots with their commands
- The administration of ferrixd: people, accounts, bans, links and events

### How it looks

- A modern, a compact and a classic view; light, dark, black and high contrast;
  colors of your own
- Everything works with the keyboard, and the keys can be changed
- On a phone it is made for one hand, and its pushes can only be read there

### What to know

- Nobody has tried it by hand on Windows, macOS or FreeBSD yet, and on Android
  only in an emulator. Please [say what does not work](https://github.com/ferrixd/ferrix-client/issues).
- The packages for Windows and macOS are not signed, and both systems warn about
  them.
- On FreeBSD, calls have no camera and no screen of one's own. Ferrix for iOS can
  only be built by yourself.
