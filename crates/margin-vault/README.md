# margin-vault · the encrypted vault

The personal vault behind `margin --features vault`: keys, encrypted SQLite storage, the relay and sync. `margin-vault`, its command line, is in [`crates/margin-vault-cli`](../margin-vault-cli). Using the vault from the app: [Margin](../margin/README.md#personal-vault).

## Start a relay and pair devices

Build the standalone CLI with `cargo build --locked -p margin-vault-cli` (it writes `target/debug/margin-vault`). The examples below assume its directory is on your PATH. For a new owner vault, run the following in a private directory.

```sh
margin-vault init --recovery owner.recovery
margin-vault info
margin-vault serve --database relay.sqlite3 --owner PUBLIC_VAULT_ID
```

When upgrading an existing relay, restart it with the same database and owner ID. Paired devices reuse their keys and cursors.

The ID printed by `init` is public. If you already opened the desktop app, use `margin-vault backup owner.recovery` and the vault ID from `info`. The relay pins that ID and serves one vault. Leave it running, then use another terminal on the owner device.

```sh
margin-vault connect ws://127.0.0.1:8787
margin-vault invite second-device.invite
```

Transfer the invitation privately. Each invitation contains a shared vault key and a distinct device credential. On the receiving native device, run `margin-vault join second-device.invite`, then open Margin or run `margin-vault sync --watch`. `invite --qr` also prints a scannable code. For separate machines, configure a `wss://` endpoint with TLS termination in front of the loopback relay **before** issuing invitations. Restart an already-open desktop app after changing its relay or credentials.

## Keys, history and recovery

The desktop app keeps a wrapping key in the OS keychain. Headless use supports `--passphrase-file PATH` when creating and opening the device. It derives the wrapping key with Argon2id. Both use authenticated encryption. Keep the **owner recovery kit offline**. On a replacement device, run `recover owner.recovery`, connect to the original relay, and run `sync` to restore the shared history it retains. Device-only data needs a backup of that device’s encrypted storage and its unlock credentials.

After pairing, each device subscribes to the vault over a WebSocket. The relay replays records after the device’s saved cursor and pushes new edits as they arrive. Documents use Loro’s binary `%ELO` updates and acknowledgements. Records above the single-frame limit use Loro fragments. Margin carries the device signatures, vault cursor and encrypted attachment chunks alongside those frames. An interrupted upload stays in the local outbox until the relay confirms its durable write. A receiver advances its cursor after it verifies and saves a complete record. [Loro encrypted sync format](https://github.com/loro-dev/protocol/blob/main/protocol-e2ee.md)

A fresh random file key, name, and size live inside the encrypted document. The relay can see opaque room, file, writer and device IDs, causal counters, record sizes, traffic timing and client addresses. It receives a separate bearer credential. Devices reopen each full checkpoint and check its version before publishing it. The relay requests checkpoints after 64 active deltas by default, retains concurrent edits, and keeps superseded records for seven days. Creating a new checkpoint requires an online, unlocked device. A compacted full Loro snapshot still contains integrated editing history. Deleting superseded ciphertext records shrinks the relay journal. Document records have a 16 MiB limit. Files move in 128 KiB chunks.

Use `margin-vault compact NOTE_ID` to request compaction immediately. `revoke --database … --owner … DEVICE_ID` blocks that credential at the relay. If a device is lost, the owner can run `rotate --recovery NEW_FILE`, then issue fresh invitations and use `refresh` on each remaining device. Previously downloaded content and keys remain on those devices. [Upstream encrypted record format](https://github.com/loro-dev/protocol/blob/main/protocol-e2ee.md) · [Upstream history investigation](../../docs/loro-history-brief.md) · [Measured encrypted range recovery](../../docs/loro-history-results.md)
