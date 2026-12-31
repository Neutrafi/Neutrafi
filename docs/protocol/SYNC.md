# Neutrafi Sync v1

**Status:** draft v1, 2026-12-26. **Protocol name:** `neutrafi.sync`.
**Protocol version:** `1`. **Transport:** HTTPS.

Sync keeps profiles, EQs, microphone files and app settings the same on all
computers of one person. It is off until that person signs in to a sync server.
Everything is encrypted on the computer before it is sent. The server stores
documents that it cannot read.

The key words MUST, MUST NOT and SHOULD have the meaning of RFC 2119.

---

## 1. Who can see and do what

The server, and anyone who gets hold of its database, **can see**:

* the account: its name, and a hash of its password or the subject id of an
  OpenID provider;
* how many computers are signed in, when each signed in and was last seen, and
  their network addresses while they are connected;
* how many documents there are, how large each is, and when it was saved.

It **cannot see** the content or name of a profile, an EQ, a microphone, a
setting or a computer, nor which kind of document it holds.

It **can** refuse service, withhold documents, delete them or offer an old
version. A client MUST therefore never treat a missing document as deleted, and
its local files stay the source of truth. It **cannot** change a document, pass
one document off as another, or pass an old version off as a new one. Only a
computer that has never seen the newer version cannot tell that one is missing.

Not protected: a computer that syncs keeps the key in its app data folder, like
the pairing key of Neutrafi Remote. Whoever can read the files of that user can
read the synced data.

---

## 2. Keys

### 2.1 Seed and derived keys

The first computer of an account makes a **seed** of 16 random bytes. All other
keys come from it with HKDF-SHA256 (RFC 5869), salt `neutrafi.sync v1` (ASCII):

| Name | `info` (ASCII) | Bytes | Use |
|---|---|---|---|
| `key_id` | `key id` | 16 | Public name of the key, sent as 32 lowercase hex digits |
| `id_key` | `document ids` | 32 | HMAC-SHA256 key for document ids |
| `data_key` | `documents` | 32 | AES-256-GCM key for documents |

The seed MUST NOT be sent to the server, written to a log, put in a diagnostics
report or shown anywhere except as the recovery key.

### 2.2 Recovery key

The recovery key is the seed as text: 28 characters in seven groups of four,
for example `K7QM-2XPD-…`. The 140 bits are the seed (128 bits) followed by the
first 12 bits of SHA-256(`neutrafi.sync recovery key v1` ‖ seed), written in
Crockford's base 32 (`0123456789ABCDEFGHJKMNPQRSTVWXYZ`), most significant bit
first.

A reader MUST ignore case, spaces and dashes, read `O` as `0` and `I` and `L`
as `1`, and reject a key whose check bits do not match.

### 2.3 Documents

A document has a **kind** and a **local id**. The server knows it by

    doc_id = hex(HMAC-SHA256(id_key, kind ‖ 0x00 ‖ local id))[0..32]

The stored bytes, the *envelope*, are

    0x01 ‖ nonce (12 random bytes) ‖ AES-256-GCM(data_key, nonce, payload, aad) ‖ tag (16)
    aad = "neutrafi.sync document v1" ‖ 0x00 ‖ doc_id (32 ASCII) ‖ version (u64, big endian)

`version` is the version that the document gets with this write. A client MUST
refuse an envelope that does not open under the id and version that the server
gave for it. An envelope is at most 1 MiB.

---

## 3. Payload

The payload is UTF-8 JSON:

```json
{
  "format": 1,
  "kind": "profile",
  "id": "room-studio-room",
  "name": "Studio room",
  "saved_at_ms": 1798286000000,
  "saved_by": "MacBook Air",
  "deleted": false,
  "seen": { "9f3c21d07be4a856": 12 },
  "parts": { "profile.json": "{…}", "room/profile.json": "{…}" }
}
```

* The reader MUST check that `kind` and `id` give the `doc_id` it asked for.
* `parts` maps a part name to text. A deletion has `"deleted": true` and no
  parts; it keeps `name` for the list of deleted items.
* `saved_at_ms` and `saved_by` are for display. No rule depends on a clock.
* `seen` says which writes this content takes into account: for each writer the
  number of its newest one, this write included. A writer is what a client
  remembers for one `key_id` (section 7); it has 8 random bytes as a name, in
  hex, and gives each write a higher number than the one before. The gap MUST be
  random, up to 2^32: a computer that was set up from a copy of another one has
  the same writer, and must not give the same number to another content. A content
  *covers* another one if none of its numbers is lower and none is missing. A
  payload in an account MUST have it; one in a backup file has none.
* A reader that meets a higher `format`, an unknown `kind`, an unknown `settings`
  id, a part that the table does not list, or a part with a schema version newer
  than its own MUST NOT apply or replace the document. It tells the person that a
  newer Neutrafi saved it. A part without a schema version counts as version 1.
* A local id is a file name on other computers: 1 to 64 ASCII letters, digits,
  `-` and `_`. A reader MUST refuse any other one.
* Every part passes the same validation as an import of that file. A document
  that fails is skipped and reported, never half applied.

| Kind | Local id | Parts |
|---|---|---|
| `profile` | Profile id. `flat` never syncs | `profile.json`; for a room also `room/profile.json` and, if present, `room/design-input.json` |
| `eq` | EQ library id | `eq.json` |
| `microphone` | Microphone file id | `microphone.json` |
| `settings` | `appearance`, `reminders`, `hud`, `apps-<os>`, `shortcuts-<os>` | `settings.json`. `<os>` is `macos`, `windows` or `linux` |
| `computer` | Random id of this installation | `computer.json`: name, system, app version, `device_id`, and for each output its name and sound |

`profile.json`, `room/profile.json`, `room/design-input.json`, `eq.json` and
`microphone.json` are the files of the app. Every client writes the same text for
the same content.

`settings.json` holds the keys of one section of `config.toml` with their names
there: `[appearance]`, `[hud]`, `[apps]`, `[shortcuts]`, and for `reminders` only
`reminder_months` of `[general]`. A key that a reader does not know is one of a
newer Neutrafi.

A computer writes only its own `computer` document. The others offer the sounds
in it, the one of an output with the same name first. `outputs` is by the id that
the output has on that computer. `correction` is the id of a profile and
`eq_entry` the id of a library EQ, or `null`; `target` and `eq` are written as in
`profile.json` and `eq.json`:

```json
{
  "name": "Studio PC",
  "system": "windows",
  "app_version": "0.1.0",
  "device_id": "4f0c…",
  "outputs": {
    "usb-dac": {
      "name": "Topping E30",
      "correction": "room-studio-room",
      "eq_entry": null,
      "target": { … },
      "eq": { … }
    }
  }
}
```

**Never synced:** volume and mute, routes, groups, output priority, sample rate
and bit depth, impulse responses and recordings, paired phones, permissions,
open at login, the online EQ search switch, the check for updates, the interface
mixer, which profile is active, and which microphone file belongs to which input.

---

## 4. Signing in

The server is an OAuth 2.0 authorization server (RFC 6749, RFC 9700) for one
public client, `neutrafi-desktop`. The app never shows a password field and
never talks to Google or another provider itself.

1. The person enters the server address. The app adds `https://` when no scheme
   is given. `http://` is allowed only for `127.0.0.1`, `[::1]` and `localhost`.
2. The app reads `GET {address}/.well-known/neutrafi-sync` (section 6.1). The
   `issuer` in the answer MUST equal the address.
3. The app opens a listener on `127.0.0.1` with a free port and opens the system
   browser at `{issuer}/authorize` with `response_type=code`,
   `client_id=neutrafi-desktop`, `redirect_uri=http://127.0.0.1:{port}/`,
   `state`, `code_challenge` and `code_challenge_method=S256` (RFC 7636).
4. The server signs the person in and redirects to the listener with `code`,
   `state` and `iss` (RFC 9207), or with `error=access_denied`.
5. The app checks `state` and `iss`, redirects the browser to
   `{issuer}/signed-in`, closes the listener and exchanges the code at `/token`.
   After an `error` it redirects the browser to `{issuer}/not-signed-in`.

A code works once, for 60 seconds. An unfinished sign-in ends after 10 minutes.
The answer of `/token` is

```json
{ "access_token": "…", "token_type": "Bearer", "device_id": "…" }
```

An error of `/token` or `/device_authorization` has the form of RFC 6749 section
5.2, `{ "error": "invalid_grant" }`, and not the one of section 6.5. A code that
is used a second time ends the token that came from it. An account that has as
many computers as the server allows gets `access_denied`.

The token is 32 random bytes in base64url. The server stores only its SHA-256.
It does not expire; it ends when the computer signs out, when another computer
of the account signs it out, or when it was not used for 400 days.

**Terminal without a browser.** `neutrafi sync sign-in` uses the device
authorization grant (RFC 8628) at `/device_authorization`. The page at
`/connect` asks for the code and says to go on only if the person started this
a moment ago. It is not offered in the app window (RFC 10027).

---

## 5. Letting a computer in

Signing in gives access to the envelopes. To read them, a computer needs the
seed. After signing in, the app reads `GET /v1/account`:

* `key_id` is `null`: nobody has claimed the account. A computer that already has
  a seed for this account claims that one again. Any other computer makes a
  seed. It claims the `key_id` with `PUT /v1/account/key` and offers the recovery
  key to save. After `409 key_changed` another computer was faster; read the
  account again.
* `key_id` equals the one of the seed this computer has: nothing to do.
* Otherwise the person chooses one of three ways: another computer lets this
  one in, the recovery key, or a new start (section 5.2).

### 5.1 Another computer lets this one in

The server only passes messages. The new computer is N, the other one is E. All
values are raw bytes, sent as base64url without padding.

| Step | Who | Message | Content |
|---|---|---|---|
| 1 | N | `request` | `pk_N` (32, X25519) ‖ `c_N` (32) |
| 2 | E | `answer` | `pk_E` (32, X25519) ‖ `n_E` (32 random) |
| 3 | N | `reveal` | `n_N` (32 random) ‖ box(`k_N`, name and system of N as JSON) |
| 4 | E | `grant` | box(`k_E`, seed) |

    c_N        = SHA-256("neutrafi.sync commitment v1" ‖ pk_N ‖ n_N)
    transcript = SHA-256("neutrafi.sync join v1" ‖ pk_N ‖ c_N ‖ pk_E ‖ n_E ‖ n_N)
    k_N, k_E   = HKDF-SHA256(ikm = X25519(sk, pk), salt = transcript,
                             info = "from the new computer" / "from the other computer")
    box(k, m)  = nonce (12 random bytes) ‖ AES-256-GCM(k, nonce, m, aad = transcript) ‖ tag
    number     = SHA-256("neutrafi.sync check number v1" ‖ transcript)[0..8] as u64,
                 big endian, modulo 1 000 000, six digits

Rules:

* E answers only after the person there chose to look at the request, so the
  computer in front of them takes it. The first answer wins.
* N fixes `n_N` with `c_N` before it can know `n_E`. E MUST check `c_N` against
  the revealed `n_N` before it shows a number.
* Both computers show the number. **Both** ask the person whether it is the
  same. E sends `grant` only after a yes there. N uses the seed only after a yes
  on N as well; otherwise a server could answer in place of E.
* N MUST check that the seed gives the `key_id` of the account.
* Each key pair is used for one request. A no on either side, a failed check or
  10 minutes end the request.

A server that sits in between must guess the number: one chance in a million per
attempt, and only when the person says yes twice.

### 5.2 New start

`POST /v1/account/reset` deletes all documents and versions of the account and
sets a new `key_id`. It is the way out when all computers and the recovery key
are lost, and the way to change the key after a computer was stolen. Nothing on
any computer is deleted. The computer that did it uploads its own data; every
other computer finds a different `key_id` and must be let in again.

A reset signs nobody out. Sign a stolen computer out first: with its token it
cannot open the new documents, but it can overwrite or delete them.

---

## 6. HTTP interface

Requests under `/v1` carry `Authorization: Bearer …`. Requests under `/v1/docs`
also carry `Neutrafi-Key: {key_id}`; if it is not the account's key, the server
answers `409 key_changed`, so a computer with an old key can never write into a
new start. JSON uses `snake_case`; times are milliseconds since 1970 in UTC.
Clients ignore unknown fields.

### 6.1 Without a token

| Request | Answer |
|---|---|
| `GET /.well-known/neutrafi-sync` | `protocol`, `versions`, `issuer`, `server_name`, `server_version`, `sign_in` (`["password", "Google"]`) |
| `GET /authorize`, `POST /token`, `POST /device_authorization` | Section 4 |
| `GET /signed-in`, `/not-signed-in`, `/connect`, `/invite/{token}` | Pages |
| `GET /healthz` | `200` when the database answers |

### 6.2 Account and computers

| Request | Answer |
|---|---|
| `GET /v1/account` | `sign_in`, `account_name` (password accounts), `key_id`, `device_id`, `used_bytes`, `max_bytes`, `documents`, `max_documents` |
| `PUT /v1/account/key` `{key_id}` | `204`, or `409 key_changed` if the account has a key |
| `POST /v1/account/reset` `{old_key_id, key_id}` | `204`, or `409 key_changed` if `old_key_id` is not the account's key |
| `DELETE /v1/account` | `204`. Removes the account, its computers, documents and versions |
| `GET /v1/devices` | `devices`: `id`, `signed_in_at`, `last_seen_at`, `this` |
| `DELETE /v1/devices/{id}` | `204`. Its token stops working at once |

### 6.3 Documents

| Request | Answer |
|---|---|
| `GET /v1/docs` | `documents`: `id`, `version`, `size`, `saved_at`. With `ETag`; `304` for `If-None-Match` |
| `GET /v1/docs/{id}` | The envelope, with `Neutrafi-Version` |
| `PUT /v1/docs/{id}` | Body: the envelope. `Neutrafi-Version`: the new version. `204`, or `409 version` with `current` unless the new version is exactly one above the stored one (0 if there is none) |
| `GET /v1/docs/{id}/versions` | `versions`: `version`, `size`, `saved_at`; newest first, without the current one |
| `GET /v1/docs/{id}/versions/{version}` | That envelope, with `Neutrafi-Version` |

The server keeps a replaced version for 30 days, at most 20 for a document and
at most `max_bytes` for an account; the oldest go first.

The list is always complete, so a client needs no cursor, and a server that was
restored from a backup needs no special case.

### 6.4 Join requests

| Request | Answer |
|---|---|
| `POST /v1/joins` `{request}` | `id`, `expires_at`. Replaces an open request of the same computer |
| `GET /v1/joins` | `joins`: `id`, `mine`, `device_id` of the computer that asks, `expires_at` and the messages so far |
| `PUT /v1/joins/{id}/answer`, `/reveal`, `/grant` `{message}` | `204`. Once each, in this order, `reveal` only from N, the others never from N. Otherwise `409 join_state` |
| `DELETE /v1/joins/{id}` | `204`, from either side |

A client asks every 2 seconds while one of its windows shows a request. While a
window is open on a computer that has the key, it asks every 20 seconds, so that
a person with both computers in front of them does not wait. Otherwise it asks
only with every sync.

"Not mine" ends the request and signs the computer with that `device_id` out.

### 6.5 Errors and limits

    { "error": { "code": "version", "message": "…", "current": 7 } }

| Status | Code | Meaning |
|---|---|---|
| 400 | `invalid` | Malformed request |
| 401 | `signed_out` | No token, or it does not work any more |
| 404 | `not_found` | |
| 409 | `version`, `key_changed`, `join_state` | See above |
| 413 | `too_large` | Envelope over 1 MiB |
| 429 | `slow_down` | With `Retry-After` in seconds |
| 507 | `full` | Over `max_bytes` or `max_documents` |

Defaults: 10 MiB and 10,000 documents for an account (deletions count as
documents), 20 computers, 300 requests a minute for a computer, 5 wrong
passwords a minute for a name. `used_bytes` counts the current envelopes; replaced
versions have their own `max_bytes`.

---

## 7. What a client does

For each document the client remembers the server version it last read or wrote,
with its `saved_at` and `seen`, and a hash of its own content right after that.
*Changed here* means that the hash differs now.

If `version` or `saved_at` differ, the client reads the document and compares
`seen` with what it remembers:

* the same: not changed there;
* theirs covers ours: *changed there*;
* ours covers theirs: *older than before*;
* neither: *changed there*, and what is here counts as changed too.

The version alone cannot tell this. A server that was restored from a backup
gives the same versions out again, so another content can have the version that
this client remembers, or a higher one, and be made without knowing ours.

One case stays open: two computers have the same writer because one was set up
from a copy of the other, both change the same document, and the server is
restored from a backup in between. Then the older change can go without a copy.

A write covers everything it replaces: its `seen` is the higher number of both
sides for each writer, plus its own. The client saves the number and the hash
before it sends a write. If the answer is lost and the account then has exactly
that number and covers the rest, the write arrived and is not a change of another
computer.

| Here | There | Result |
|---|---|---|
| – | new or changed | Take it |
| new or changed | – | Upload it |
| deleted | – | Upload a deletion |
| – | deleted | Delete here. If it is in use here, ask first |
| changed | changed, same content | Remember the new version |
| changed | changed | **Keep both** |
| changed | deleted | Upload ours; an edit wins over a deletion |
| deleted | changed | Take theirs |
| new, changed or – | missing, or older than before | Upload ours |
| deleted | missing | Forget it |
| deleted | older than before | Upload a deletion |

**Keep both:** the version in the account keeps its id and name. Ours is saved
as a copy with a new id and the name `Studio room (from MacBook Air)`. Whatever
used the old one here uses the copy, so nothing audible changes. The copy is
saved first. Its id comes from the content, so a crash in between does not make
a second one. For `settings` there is no copy: ours is uploaded, except the first
time they meet the ones of an account, which are taken.

More rules:

* What a client remembers belongs to one `key_id`. With another one it starts as
  if it met the account for the first time.
* The `computer` document of this installation is only written, never taken, and
  only when it changed here or the account lost it. Two installations with the
  same id would otherwise write it in turns.
* Two contents are the same if this computer would store them the same way. An app
  of another version may write the same content in another way. The time of the
  last change in `eq.json` does not count.
* A document that is damaged or not valid in the account is neither applied nor
  replaced.
* Only a file that is gone counts as deleted. One that cannot be read is left
  alone and reported.
* A change to the correction that is playing is applied, and a notice offers to
  go back to the previous one.
* Changes are not applied while a measurement, a level check or a blind test
  runs. They wait.
* If one sync would delete more than three and more than half of the documents
  of this computer or of the account, it asks first. `computer` documents do not
  count. Everything else goes on while a question is open, and an answer is only
  for the deletion that was asked about.
* After `409 version` the client reads the list again and starts over. After
  `429` or `5xx` it waits: `Retry-After`, else 1, 2, 5, 15 and then 30 minutes.
* After `401` it stops, keeps everything, and asks the person to sign in again.
* It syncs shortly after the start, 5 seconds after a change, when its window
  gets the focus, on **Sync now** and every 5 minutes.
* Signing out, a new start and deleting the account never delete anything on a
  computer.
* The first time an account that already holds something meets this computer,
  the app shows what is on both sides before it changes anything. App settings
  are taken from the account only if the person says so; otherwise they do not
  sync on this computer.
* A computer has two switches: *Your sound* (`profile`, `eq`, `microphone`) and
  *App settings* (`settings`). A kind that is off is ignored in both directions
  and never looks like a deletion. Settings that are turned on later take the
  ones of the account, after a question. A sound that went away here while the
  switch was off comes back from the account.

---

## 8. Backup file

A backup needs no account. It is a ZIP file, `.neutrafi-backup`, with
`backup.json` (`format`, `created_at_ms`, `computer`, `app_version`) and one
`documents/{number}.json` for each document, holding the payload of section 3.
It is **not encrypted**, and the app says so.

Restoring replaces, renames and deletes nothing on this computer:

* Same content: nothing happens.
* A document of the file whose id is used here with other content comes in as a
  copy with a new id, named after the computer that wrote the file, for example
  `Studio room (from Studio PC)`. What is here keeps its id and name.
* App settings of the file are taken, and then replace the ones here, only if the
  person ticks them; `apps-<os>` and `shortcuts-<os>` only on the same system.
* The sounds in the `computer` document of the file are offered like the ones of
  another computer.

While sync is on, restored documents are ordinary new local documents and upload
with the next sync. A reader MUST limit the size of the file, of what it unpacks
and of each entry.

---

## Appendix: test vectors

Made with a separate program that shares no code with Neutrafi. Bytes are in hex
unless they are messages; long values continue on the next line.

**Keys** (sections 2.1 to 2.3)

    seed          000102030405060708090a0b0c0d0e0f
    key_id        5ae119b2a90bb09e53d283eaa8df09cb
    id_key        de6e5ffb6b53d10e29ab69c6fa1c8039fc481203f9f3613e2c45a55adcd8eea9
    data_key      5260408a328b42a5d2f9bf46602ea9f7f0f0b9d9212dc0f0a995aabcd8c36da7
    recovery key  000G-40R4-0M30-E209-185G-R38E-1W46
    doc_id 1      e356ac47630a7a177aa44fa86f1b403f
    doc_id 2      0cac828370def2a9687ee183a5e8acae

`doc_id 1` is kind `profile` with id `room-studio-room`, `doc_id 2` is kind
`settings` with id `hud`.

**Envelope** (section 2.3) of the 12 bytes `{"format":1}` for `doc_id 1`, version 7
and the nonce `202122232425262728292a2b`. They are no valid payload.

    envelope  01202122232425262728292a2b85cddbf1b1175b64cabf9776e7a3d0aadf80fb
              a514ab954a3b52e869

**Letting a computer in** (section 5.1). The private keys are 32 times `11` for N
and 32 times `22` for E, `n_N` is 32 times `33`, `n_E` is 32 times `44`. Both
boxes use the nonce above. N introduces itself with
`{"name":"MacBook Air","system":"macOS"}`, and E grants the seed above.

    pk_N        7b4e909bbe7ffe44c465a220037d608ee35897d31ef972f07f74892cb0f73f13
    pk_E        0faa684ed28867b97f4a6a2dee5df8ce974e76b7018e3f22a1c4cf2678570f20
    c_N         a7e35b3e368f3a87fbcdd18f40e262b26498b8cc4d567d0e96388a473d458b1e
    transcript  895ef078e03bd9dafd85a722467b8d8004ef9b3e8fdeef79bdd86f7443a0b5cf
    k_N         32ac51814af3f0a2e5ee5392544554539b72074409ea6a12188b89eab6a7eb83
    k_E         6021023c5c0b2986bb40b015d1c12747bee98cbb006d7ec1f55e7d9490ef7ac2
    number      000774
    request     e06Qm75__kTEZaIgA31gjuNYl9Me-XLwf3SJLLD3PxOn41s-No86h_vN0Y9A4mKy
                ZJi4zE1WfQ6WOIpHPUWLHg
    answer      D6poTtKIZ7l_Smot7l34zpdOdrcBjj8iocTPJnhXDyBERERERERERERERERERERE
                RERERERERERERERERERERA
    reveal      MzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMgISIjJCUmJygpKivLuLbO
                qNrHX2e7m0d0-jvPf1RU93ua-1u0mI4rJCng5EiJDNi1uqWs6iAYybtHjn_Ft5lx
                0hnX
    grant       ICEiIyQlJicoKSorGUTCDMN_a00Zutjdc0N9eqbph87zNC5EYym1G1n-QUE
