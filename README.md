# WARK

WARK (WebAssembly RunKit) executes WASI-enabled WebAssembly modules inside a constrained runtime, reports cost/memory usage, and supports judge workflows over HTTP.

## Installation

### Cargo

```bash
cargo install wark
```

### Docker

```bash
docker run --rm -p 33000:33000 jacoblincool/wark server
```

## Web (WASI in Browser)

WARK supports browser builds with the `web` feature on `wasm32`.

Build the Rust library:

```bash
cargo build --target wasm32-unknown-unknown --features web --lib
```

Generate browser bindings:

```bash
cargo install -f wasm-bindgen-cli --version 0.2.113
wasm-bindgen \
  --target web \
  --out-dir web/pkg \
  target/wasm32-unknown-unknown/debug/wark.wasm
```

JavaScript usage:

```javascript
import { run_wasi } from "./web/pkg/wark.js";

const response = run_wasi(new Uint8Array(wasmBytes), 1_000_000n, 64, "");
console.log(response);
```

Web backend notes:

- WASI execution works in browser builds.
- Budget metering is unified across native and browser builds through wasm instrumentation.
- Metering uses a weighted opcode table (for example `mul > add > local.get`).
- Metering budget must be `<= 9,223,372,036,854,775,807` (`i64::MAX`).
- Memory limit validation is enforced from observed linear-memory pages after execution.
- `operations` currently returns an empty map.
- For untrusted modules, execute `run_wasi` in a Web Worker to avoid freezing the UI thread.

## Configuration

WARK now uses strict typed configuration loading at startup.

- `APP_SECRET` (required): JWT validation secret for HTTP routes.
- `MAX_COST` (optional, default `1000000000`): maximum accepted request cost.
- `MAX_MEMORY` (optional, default `4096`): maximum accepted request memory in MB.
- `PORT` (optional, default `33000`): HTTP bind port.
- `REMOTE_INPUT_CACHE` (optional, default `moka`): `moka`, `mem`, `cacache`, `true`, `1`, `off`, `none`, `disabled`, `false`, `0`.

Invalid values are startup errors (no silent fallback parsing).

Runtime determinism notes:

- WASI `clock_time_get` is forced to `0`.
- WASI `random_get` is deterministic and uses a fixed seed `0`.

## CLI

```bash
wark run [OPTIONS] <module>
```

Common options:

- `-m, --memory <memory>`: memory limit in MB.
- `-c, --cost <cost>`: instruction budget.
- `-i, --input <input>`: input file path (`-` for stdin).
- `--stderr <file>`: redirect stderr to file.
- `-n, --no-report`: suppress stderr resource report.

## Server

```bash
wark server
```

### Auth

Routes require `Authorization: Bearer <jwt>`.

### `POST /run`

Request:

```json
{
  "cost": 1000000,
  "memory": 64,
  "input": "",
  "wasm": "<base64 wasm>"
}
```

Success response:

```json
{
  "success": true,
  "cost": 1234,
  "memory": 1,
  "stdout": "",
  "stderr": "",
  "message": null,
  "code": null
}
```

Error responses keep the same shape and now include a machine-readable `code`:

```json
{
  "success": false,
  "cost": null,
  "memory": null,
  "stdout": null,
  "stderr": null,
  "message": "Invalid wasm",
  "code": "INVALID_WASM_BASE64"
}
```

### `POST /judge`

Request:

```json
{
  "wasm": "<base64 wasm>",
  "specs": [
    {
      "judger": "IOFast",
      "input": "",
      "output_hash": "<sha256 hash>",
      "cost": 1000000,
      "memory": 64
    }
  ],
  "callback": "https://example.com/callback"
}
```

`/judge` responses now include machine-readable `code` fields for top-level and per-result error cases.

## Tests

```bash
cargo test --all-features --all-targets
cargo test --no-default-features --all-targets
cargo check --target wasm32-unknown-unknown --features web --lib
```

The repository now includes unit, integration, and property tests across runtime, config, CLI, judger, and HTTP routes.

## Benchmarks

List benchmarks:

```bash
cargo bench --all-features -- --list
```

Run Criterion benchmarks:

```bash
cargo bench --all-features
```

Run end-to-end CLI smoke benchmarks with hyperfine:

```bash
./scripts/bench.sh
```

## Final Validation Commands

```bash
cargo fmt --all --check
cargo clippy --all-features --all-targets -- -D warnings
cargo test --all-features --all-targets
cargo test --no-default-features --all-targets
cargo bench --all-features -- --list
cargo check --target wasm32-unknown-unknown --features web --lib
```
