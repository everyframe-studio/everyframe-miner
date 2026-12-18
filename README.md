# EveryFrame miner

Run an EveryFrame miner on Bittensor **SN117** with `everycli` and an attested
cloud worker. The worker receives jobs from the EveryFrame coordinator, calls
your configured generation providers, and returns signed completion receipts.
It does not run generation models locally, so you do not need a GPU.

Commands are direct: `everycli doctor`, `everycli status`,
`everycli balances`, and so on. No command prefix is needed. Existing scripts using
the older namespace remain compatible. `everycli update` upgrades the CLI;
`everycli worker-update` updates the existing worker using its latest compatible
signed release.

New to mining? Run `everycli ui` for a guided setup page and status dashboard
in your browser (see [Set up in your browser](#set-up-in-your-browser-everycli-ui)).

This source tree includes the worker, the CLI with built-in updates, native
provider contracts, flexible Studio video and media contracts, and sixteen
provider integrations. See the [direct provider guide](DIRECT-PROVIDERS.md) and
[additional provider models](PROVIDER-EXPANSION.md).

Before joining, review and accept the [Miner Terms of Service](docs/miner-terms.md)
in the setup guide or with `everycli terms`. Miners must obtain required provider
permissions for resale and serving third-party requests, and contact providers
directly for approvals and discounts. A working API key is not approval.
See [acceptance and unattended setup](docs/miner-terms-acceptance.md).

The v1.0.0 integration also includes optional [automatic provider-price offers](docs/automatic-offers.md): explicit model selection, price previews, discount ceilings and estimated exposure limits. It stays off until enabled.

The direct Google integration adds Gemini Omni Flash, four Nano Banana image
models, Lyria 3.5, and both Gemini 3.8 TTS models. See the [Google provider
guide](GOOGLE.md) for supported settings, references and compatible-worker requirements.
Available jobs depend on the coordinator's
enabled models, current pricing, your credentials, and your active offers—not
every model in the registry is necessarily available for mining.

## What's new

v1.4.2 adds [Kling 4.5 Preview through Fal](KLING45.md). Update your worker to
offer 3–45 second videos in 480p Draft or 1080p. A shot can start from text,
an opening frame, a closing frame or both frames. Set the new offer separately
in **Models → Not offered**. Your existing Kling 4.0 offers stay unchanged.

v1.3.5 checks for a changed worker configuration before a first deployment. If an earlier attempt stopped at `provision_intent`, run `everycli update` and then `everycli reconcile` in the original profile.

v1.3.2 adds Seedance 2.5 text-to-video support for VidLab, Higgsfield, Kie.ai, PiAPI, and Revana AI. Run `everycli update`, then `everycli worker-update --check` to check for a compatible signed worker. [Release notes](RELEASE-NOTES-v1.3.2.md)

The coordinator negotiates up to 10 concurrent jobs per compatible worker. Earlier parallel workers retain five slots and serial workers retain one. Run `everycli fal-concurrency` to see your miner's fal setting or `everycli fal-concurrency --limit 5` to change it (1–5, default 2). Shared-account limits can reduce effective capacity. A lower setting takes effect as current jobs finish.

v1.3.0 lets a compatible signed worker handle up to five jobs at once when the coordinator enables parallel scheduling. Each provider account has its own concurrency limit. The UI groups models that need attention and keeps confirmation controls visible during long batch reviews. Run `everycli update`, then `everycli worker-update --check` to check availability for your miner.

v1.2.7 adds direct Vidu and Stability AI routes and expands the WaveSpeedAI catalog. Run `everycli update`. To serve Vidu or Stability AI jobs, install the compatible signed worker when it is offered, add the provider credentials, and review the new routes in Models.

v1.2.6 adds a verified encryption key refresh for existing Phala dstack 0.5.15 workers. Update the CLI, then use `everycli reconnect --refresh-encryption-key` if the worker reports `encryption_key_changed`.

v1.2.5 restores provider key changes and worker updates on existing Phala VMs whose KMS reference changed during an OS migration. Run `everycli update`. If you have saved provider keys awaiting application, run `everycli apply-api-keys` from the same profile, then resume after fresh attestation.

v1.2.4 adds native BytePlus Seedance 2.5 Flash worker support and a fallback for ModelArk Singapore result downloads. Run `everycli update` to update the CLI. BytePlus miners can install the compatible signed worker with `everycli worker-update` when it is offered.

v1.2.2 fixes dashboard polling that could block worker updates while the UI is open. Saved updates keep their Continue/Cancel controls after failed checks, and actions blocked before submission show **Not started**. Run `everycli update`, then reopen `everycli ui`. If an update is unfinished, choose **Worker → Continue worker update**. These dashboard fixes do not require a new worker deployment. v1.2.2 also adds [Veo 3.1 negative prompts](docs/veo-negative-prompts.md) through OpenRouter and Fal; update the compatible worker and explicitly offer the new contracts to serve those jobs.

v1.2.1 adds the expanded OpenRouter Veo 3.1 contract: 4, 6 or 8 seconds, 720p or 1080p, landscape or portrait, audio and first/last frames. Workers already on v1.2.0 can receive it through the signed catalog; review `studio/openrouter/google/veo-3.1` on the Models page to place an offer. See [Veo setup](docs/worker-model-catalog.md#veo-31).

v1.2.0 adds signed model catalog refreshes for existing provider adapters and reviewed provider delivery policies. Install the compatibility worker once; compatible future model additions can then arrive between jobs without another binary update. The Models page highlights new offerable models and keeps **Not offered** focused on models you can offer. See [model catalog refresh](docs/worker-model-catalog.md).

v1.1.1 improves [automatic offers](docs/automatic-offers.md): check prices first, choose models that pass your limits, and see per-model reasons when a price check fails. It also adds longer bounded coordinator requests and VEED input-second pricing support. Update the CLI and reopen the UI; automatic-offer users should also install the matching signed worker.

v1.1.0 adds direct [Alibaba Cloud, BytePlus and Volcengine](ASIAN-PROVIDERS.md) providers for Wan, Qwen Image, Seedance and Seedream, including the reviewed download, update-recovery and provider-error fixes.

In v1.1.0, Fal readiness uses a cached authenticated key check.
Workers do not poll Fal's public model catalog. A failed metadata or key-check
request does not disable all Fal models; confirmed invalid keys and reviewed
model retirements still block work. See [Fal readiness](docs/fal-readiness.md).

v1.1.0 adds [WaveSpeedAI](WAVESPEED.md), including 85
reviewed endpoints, plus automatic offers for 10 Fal video contracts. New provider
capabilities require the coordinated server and signed worker update.

See the [latest release](https://github.com/everyframe-studio/everyframe-miner/releases/latest)
for what changed, how to upgrade and whether a worker update is needed. Notes for
earlier releases are on the [releases page](https://github.com/everyframe-studio/everyframe-miner/releases).

To upgrade, run `everycli update`, then reopen `everycli ui`. When a release needs
a new worker, choose **Update worker** in the UI (or run `everycli worker-update`).
Updating the CLI alone never changes a running worker. Saved keys, offers and
discounts are kept; newly added models need their own offers.

Provider guides: [direct providers](DIRECT-PROVIDERS.md), [OpenRouter](OPENROUTER.md),
[Google](GOOGLE.md), [Pika](PIKA.md), [WaveSpeedAI](WAVESPEED.md), [Kling 4.0 through Fal](KLING4.md),
[Kling 4.5 Preview through Fal](KLING45.md) and
[additional provider models](PROVIDER-EXPANSION.md).

### Model IDs

The **EveryFrame contract ID** is used with `everycli offer --model`. The
**Provider API ID** is the underlying provider's ID; for example,
`direct/openrouter/veo-3.1` maps to `google/veo-3.1`. Never paste a
`studio/` or `direct/` contract ID into the provider's API.

The Models page lists **Candidates / retired** separately from supported models.
Retired models cannot receive new offers, but existing offers can still be
withdrawn and past jobs stay readable. A listed model is not proof of adequate
funds, capacity or successful generation.

### Job history and earnings

```sh
everycli jobs                            # newest 20 of your own attempts
everycli jobs --status failed --limit 20
everycli jobs --model direct/vivix/vivix-w1
everycli jobs --summary                  # all-time counts by model
everycli earnings
```

The same views are under **Job history** and **Earnings** in `everycli ui`.
Earnings separates pending review, approved work and reward-eligible value. The
eligible value is part of approved work, not an extra payment, and estimated
provider costs are not an invoice. These reports never approve work, change
offers or repeat generations.

### Recover a deleted worker or a rejected authorization

If you deleted a worker (including directly in Phala), or the coordinator rejects
your saved miner authorization (HTTP 401), run `everycli reconnect` in the same
profile, or use **Worker → Reconnect profile**:

```bash
everycli reconnect --wallet your-wallet --hotkey default
everycli doctor
```

Reconnect asks before retiring an old binding, needs a proof from the same local
hotkey and keeps your API keys, offers, discounts and history. It never creates,
deletes, starts or updates a VM. Afterwards, use **Deploy worker** if the old VM is
gone. A 401 is separate from a Phala API-token error; check your computer's clock first.

If an attested dstack 0.5.15 worker reports `encryption_key_changed`, run
`everycli reconnect --refresh-encryption-key` from the existing profile.
Review the refresh, then apply saved provider keys when you are ready for the VM
to restart. The refresh verifies the app’s signed Phala key and updates the local pin.

## Worker failure diagnostics and safe failover

The safe-failover worker patch reports fixed submission error codes rather than
hiding all failures behind the job deadline. It requires the matching coordinator
deployment and a signed `everycli worker-update`; installing a CLI alone does not
update your VM. Use `everycli status --json` and inspect
`coordinator.recentFailures` after updating. Old failures cannot be reconstructed
when the previous worker discarded their cause.

Confirmed pre-generation authentication, billing or capacity rejections can move
the same job to another eligible miner, up to three distinct miners. A replacement
must have a current offer within the existing price/budget; customer inputs and
the original deadline are preserved. There must be an available alternative miner.
Moderation and invalid requests fail without cross-miner retries. Lost responses,
unknown submissions and already-submitted paid jobs are not blindly regenerated.

Fresh, current-policy attested zero-balance reports exclude unfunded provider
offers. Unsupported, stale and unavailable balances are not treated as zero.
Vivix W credits are checked separately from A credits. A known zero W balance
blocks W1 jobs; a positive balance is allowed, without assuming it can fund every
possible job. An unavailable query is not treated as zero. The workspace must be
the one associated with the worker's actual API key.

## Install everycli as a miner

Use a **prebuilt `everycli` binary**. You do not need a compiler, a language runtime,
Docker, a GPU, or a clone of this repository on your computer to run the CLI.
The miner worker runs separately in the deployed cloud workload.

Install with one command:

```sh
curl --proto '=https' --tlsv1.2 -LsSf \
  https://github.com/everyframe-studio/everyframe-miner/releases/latest/download/everycli-installer.sh | sh
```

Prebuilt binaries and checksums are published on
[GitHub Releases](https://github.com/everyframe-studio/everyframe-miner/releases).
No GitHub account or token is needed to download them. A source-code archive is
not a prebuilt CLI download.

The installer detects your platform, verifies the binary's SHA-256 checksum, and
installs into `~/.cargo/bin` (or `$CARGO_HOME/bin` if configured). No development
toolchain is installed or required. It adds a PATH entry to `.profile`, `.bashrc`, and `.zshrc`
without duplicating the entry; symlinked profiles are left unchanged. If the bin
directory is already on your PATH, you can use `everycli` immediately. Otherwise,
run the source command printed by the installer or open a new terminal, then:

```sh
everycli --version
everycli --help
```

Linux x86-64/ARM64 builds require glibc 2.35 or newer (for example, Ubuntu 22.04+).
macOS Intel and Apple Silicon builds run on the corresponding release CI runners
(macOS 15 and 14 respectively). Older macOS versions are not validated. Native
Windows and Alpine/musl Linux are not supported; use a compatible Linux under WSL
on Windows. `curl` and either `sha256sum` or `shasum` are needed for installation.

To avoid modifying shell profiles, pipe into `EVERYCLI_NO_MODIFY_PATH=1 sh`
instead; add the bin directory to
PATH yourself. Fish users should use this option and configure their Fish PATH.

### Set up in your browser (everycli ui)

Prefer a guided page to terminal commands? After installing, run:

```sh
everycli ui
```

It opens a local page with:

- a step-by-step **setup guide** (hotkey check, Phala token, provider keys, profile, deploy, activate, models, resume)
- a live **status dashboard** (health checks, jobs, balances and earnings)
- **model offers**, checked **API keys** and **worker actions** (pause, resume, update, apply keys, shut down, delete and replace)

The **API keys** page shows provider balances, status and check times. Its Refresh
button preserves any key you are typing. Saved-key balances can be checked before
hotkey initialization; Vivix balances are shown in W credits.
Balance and key checks allow 30 seconds per request. Supported balance queries run
concurrently, and providers without a balance lookup appear last in the balance table. See
[provider balances and Google billing alerts](docs/provider-balances.md).

Every action runs the same everycli command and asks the same questions. Anything
that costs money shows the live price and needs you to type `yes`, as in the
terminal. The page and the terminal share one profile, so you can switch between them.

The page listens only on `127.0.0.1`, and the link printed in your terminal works
once (opening it prints a fresh link for another tab). Keys you enter go straight
into your owner-only profile and are never shown again. Closing the page or
stopping `everycli ui` (Ctrl-C) never stops your worker.

On a remote server, forward the port from your own computer, then open the printed link:

```sh
ssh -N -L 47117:127.0.0.1:47117 <user>@<server>
```

Options: `--port N` (default 47117, or the next free port), `--no-open` (print
the link without opening a browser), plus the usual `--network` and `--state-dir`.

### Upgrade everycli

```sh
everycli update          # Install the latest stable CLI; no login needed
everycli update --check  # Check for an update without changing anything
everycli --version
```

The built-in updater verifies the release checksum, then atomically replaces
the executable in place. It does not access miner credentials, deploy anything,
change profiles, or update running workers. A failed download or checksum
check leaves the old executable intact. It will not automatically downgrade. Run updates as
the account that owns the installation; no sudo is needed for a normal install.

Normal output is readable text, with download percentage/size and verification
and installation stages. If the server does not provide a size, it shows bytes
downloaded instead of guessing a percentage. Progress goes to stderr; redirected
logs use plain milestone lines. `everycli update --json` and
`everycli update --check --json` suppress progress and print one JSON result for scripts.
Human-readable update messages prefix versions with `v`; JSON version fields
do not.

An upgrade is performed by the **currently installed** CLI. Older versions may
still print their old output during that one upgrade; the new display applies
once the new executable is installed.

`everycli update` upgrades the **CLI**; `everycli worker-update`
updates a **deployed worker** using an approved signed release. If a documented command is missing, check
`everycli --version` and upgrade (rerun the installer for older CLIs without an
`update` command).

Checksums detect corrupted or mismatched downloads, not a compromised publisher.
CLI release signing is postponed: the CLI does not download or require `.sig`
files, OpenSSL or a release signing secret. Trust currently rests on the official
GitHub repository, HTTPS and release access controls. TEE attestation, signed
worker configurations, session proofs and job receipts remain mandatory.

If you installed with `cargo install`, upgrade with `cargo install` again:
`everycli update` and auto-update never replace a cargo build
(`cargo_install_update_disabled`); `everycli update --check` still works.

### Offline worker updates (opt-in)

Upgrade your CLI, then install the compatible signed bootstrap on your existing
worker. Updating the CLI alone does not install the supervisor:

```sh
everycli update
everycli worker-update --check
everycli worker-update
everycli doctor
everycli worker-auto-update --enable
everycli worker-auto-update
```

Wait for fresh worker admission before enrollment. If the worker update is still
pending, follow its displayed recovery steps rather than redeploying a second VM.
In `everycli ui`, open **Worker → Automatic worker updates** to check status,
enable after confirmation, or disable future automatic stages.

Unlike automatic CLI updates, it uses a separate, pinned supervisor inside the
existing Phala VM, so the management computer can be offline. Enrollment needs
an approved bootstrap worker, fresh attestation and explicit consent to store
the Phala management token and scoped credentials in the isolated supervisor.
Use a dedicated Phala workspace. No wallet secret is transferred.

`everycli worker-auto-update --enable` opts in after confirmation;
`everycli worker-auto-update` reads remote status and `--disable` stops further
automatic stages. Disabling does not stop hosting charges or erase an unfinished
recovery journal. Signed updates drain jobs, preserve the previous accepting or
paused state, and require fresh attestation before returning to service. Failed
admission can trigger a signed rollback; uncertain cloud operations are never
blindly repeated. See [the recovery and security contract](AUTOMATIC-WORKER-UPDATES.md).

### Automatic CLI updates

Native user installations check for the latest stable release in the background
after successful interactive commands, at most once every six hours. Downloads
are checksum-verified and atomically installed; the new version runs on the next
invocation. Your current command completes normally, even when an update fails.

```sh
everycli auto-update            # Show settings and the last attempt
everycli auto-update --disable  # Opt out; manual everycli update still works
everycli auto-update --enable   # Restore the default
everycli auto-update --json     # Structured settings/result, no background work
```

`EVERYCLI_DISABLE_AUTO_UPDATE=1` also disables background updates. No background
check runs for JSON, CI, non-interactive, help, version, or explicit update commands.
Auto-updates are restricted to owner-managed official binaries in
`${CARGO_HOME:-$HOME/.cargo}/bin/everycli` (where the installer puts them) or
`~/.local/bin/everycli`. A `cargo install` build in any cargo install root
(recorded in that root's `.crates.toml`/`.crates2.json`) is a source build and is
never auto-updated: rerun `cargo install` to upgrade it. Build directories,
package-manager paths, custom symlink launchers and unsafe permissions remain
manual. Settings and the last result live separately from
miner profiles in `~/.config/everycli-updater/`. No daemon or system service is installed.

Only the CLI executable is updated: cloud workers, saved keys, model offers,
discounts, running jobs and routing are never changed. Install this feature once
using `everycli update` after its release; older CLIs cannot gain auto-update
behavior without that first manual upgrade.

## Guided setup and command help

For a new miner, use the interactive wizard:

```sh
everycli setup --wallet my-wallet --hotkey default --max-hourly-usd 0.05
```

It checks registration, asks you to accept the Miner Terms, prompts privately for
keys, initializes the signed profile, then shows the live hosting quote for your explicit confirmation.
Optionally add `--provider fal` (or another generation provider) to configure
just that provider plus Phala. Use a Phala **workspace token from Settings →
API Tokens**, not a Private AI inference key. The hourly ceiling excludes
storage and is not a total budget.

The wizard stops on a failed step, an existing/uncertain deployment, or an
existing remote worker. It does not register on-chain, automatically activate
keys, resume paid work, or submit generation. Keep the original profile after
any interrupted deployment; use `status` and `reconcile` before retrying.
Deployment is step 4, not the end of setup. The final message gives steps 5–11
for readiness checks, activation, fresh attestation, resuming and model offers;
it does not mark the miner ready merely because the VM was created.
To show the checklist again from the original
management profile, without creating a VM or changing the worker:

```sh
everycli setup --continue
```

This reads the local deployment journal, not live readiness. Use the same
`--network` and `--state-dir` for the follow-up commands. It stops on an uncertain
operation until you reconcile it. Follow only the steps still needed; it never
activates keys or resumes paid work for you.

Every command has its own help and example, without needing a profile:

```sh
everycli help
everycli help deploy
everycli deploy --help
everycli setup --help
```

For automation, use the individual commands below instead of the interactive
wizard. Commands that need confirmation require `--yes` when there is no terminal
or when using `--json`. New `setup` is interactive and does not accept `--yes` or
`--json`; the read-only `setup --continue` checklist also supports `--json`.

Registration, key changes and update checks print readable summaries by default;
use `--json` for structured output. Key prompts show **Saved — Enter keeps existing**
or **Not saved — Enter skips**, without exposing key values. Removing an absent
key reports that nothing changed and does not ask for confirmation.

`providers` shows a table of saved-key presence, release permissions, and the
reason a provider is unavailable. Before initialization, release permission is
**Unknown** (`null` in JSON), not denied. A saved key is not proof of API access
or worker readiness. Use `--json` for structured output.

CLI success exits with `0`; unsuccessful checks and command errors exit with `2`.
Missing-profile responses use the same error code, message, and exit status
across commands. JSON diagnostics contain `ok`, `error`, `message`, and `next`,
with `file` when a local file is involved. No credential contents or raw provider
responses are printed. `doctor` may also include its structured `checks` list.

## Balances and offer tables

### Check whether your miner is ready

```bash
everycli health          # Green PASS / amber WARN / red FAIL readiness checklist
everycli status          # Deployment, routing, offers and job activity as tables
everycli health --json   # Structured checks; exit 0 only when all checks pass
everycli status --json   # Full status fields, unchanged for scripts
```

All green in `health` means the current readiness checks passed: local profile,
signed configuration, coordinator, cloud workload, fresh attestation/heartbeat,
routing and support for your active model offers. Missing capability evidence is
an amber warning, never an assumed pass. `health` exits with code 2 if any check
fails or cannot be verified. These commands are read-only: no activation, restart,
new deployment or paid generation is performed.

Readiness does **not** guarantee traffic, provider funds, future successful jobs or
earnings. Historical accepted jobs are displayed separately as evidence of past
work, not a live test of every model. Zero active jobs is normal when idle. Use
`everycli balances` to check supported account balances separately. A saved key
not allowed by your worker release prevents an all-green result, but does not by
itself stop other supported providers from serving.

Colors appear in supported interactive terminals. Piped output stays plain text;
set `NO_COLOR=1` to disable colors. State labels remain visible without color.

`everycli offers` displays each model, provider, offer status, discount and
readiness. With an updated coordinator, the table includes Studio's API-backed
catalog, including integrated models not yet enabled for your worker.
`Pricing required` and `Worker release required` are **not** runnable offers.
Discovery does not enable models or place bids. Local-only rendering is excluded.
Older coordinators still return only their admitted model list.

Models prefixed with `studio/` use settings-bound video, image or audio contracts:
supported formats, resolutions, lengths and reference media are bound to the
signed job. They require a matching signed **worker**
update, the provider key, and a new explicit offer; an old text-only offer does
not authorize them. Updating the CLI alone does not update the deployed worker.
Run `everycli worker-update --check`, then review `everycli offers --json`.
For video, the base quote is a five-second reference point, not a fixed price for
every job. Image and audio contracts use their own units and settings.
The coordinator calculates each job's value and spending reservation from
its actual settings and reference inputs before applying your discount.
Unsupported combinations and unpriced reference inputs remain unavailable.

The discount applies to the base miner reward—not the provider's API charge.
Use `--json` for all readiness blockers and local key/release-permission fields.

**Known customer-billing limitation (13 October 2026):** a 10% miner bid reduced
the tested serving value from $0.20 to $0.18, but Studio still charged 30 credits,
not 27. Passing the miner discount through to customer credits is intended but
not implemented in this tested path. Do not advertise that saving as delivered.

If `doctor` says a saved provider key is not permitted by the signed deployment,
this is **not an API authentication failure**. Updating everycli alone does not
update the cloud worker or its permitted keys. Keep the existing profile and
worker; apply the signed app-specific worker update when available, reconcile,
activate, wait for fresh attestation, then resume. Do not deploy a second VM.

```sh
everycli balances          # Remaining account credits in USD
everycli offers            # Model / provider / offer / discount / readiness
everycli balances --json   # Includes timestamps and stale flags
```

Balance reads support Fal, OpenRouter, WaveSpeedAI, Vivix (W credits), BFL, Runway and Phala
prepaid credits. BFL and Runway credits are converted at their published one US
cent per credit. MiniMax, Replicate, Google, Luma and ElevenLabs publish no
balance endpoint this tool reads yet, so they display `unsupported`; failed checks display
`unavailable`, never a fabricated zero. Balances are account-level and may be
shared by multiple miners; do not add them across miners or treat them as profit.

Failed local checks include a safe reason and next step, such as HTTP 401
(authentication rejected), HTTP 403 (access forbidden), HTTP 429 (rate limit),
DNS failure, timeout, connection/TLS failure, or an invalid balance response.
`--json` includes each row's `diagnostic.code`, `message` and `next`.
Failed coordinator reads or publishes include `remoteError`; local balance
results remain visible even when publishing fails. The command exits with code 2
if a balance is unavailable, no rows are available, or a requested publish fails.
Unsupported providers and stale successful snapshots are labeled separately.
Remote snapshots from the existing protocol do not contain failure reasons:
refresh from the key-holding device for a live diagnosis. No raw provider
response, credential or authentication header is printed or published.

Phala includes paid and granted credits, not a post-paid spending limit; outstanding
invoices are not deducted here. OpenRouter's result is account credit, not a per-key budget.

Your normal Fal key reads the account balance. OpenRouter needs a management key
for account credits. Optional billing keys can be stored privately on your
management device (a Fal admin key reads Fal's documented billing API instead):

```sh
everycli set-api-keys --provider fal-billing
everycli set-api-keys --provider openrouter-billing
```

These billing-only keys are **never deployed to the worker**. Do not replace your
generation key with a billing/admin key. Phala uses the existing locally saved
hosting key. Keys are saved owner-only, unencrypted, like other CLI credentials.

To view balances on a second device using just your hotkey, explicitly sync from
the initialized profile on the device holding those API keys:

```sh
everycli balances --publish
```

Only fixed provider names, amounts, statuses and timestamps go to your miner's
authenticated coordinator view—no API keys or raw provider responses. Then run
`everycli balances` on the hotkey-only device. These are **owner-reported
snapshots**, not live provider queries from the second device. Repeat `--publish`
to refresh; snapshots are marked stale after 15 minutes. No background sync or
worker restart is performed automatically. Use the same `--state-dir` on each
command when managing multiple profiles. Publishing requires the coordinator
balance endpoint; reading still works against older coordinators with local keys.

## Set up a miner

Run `everycli update` first so you have the latest everycli release. Updating the CLI does not migrate an
existing token-based worker automatically.

Before deployment, you need:

- A miner hotkey registered on SN117. `register-hotkey` checks and records subnet
  membership; on-chain registration is done separately using your wallet tool.
- A funded Phala Cloud account and its API key for the attested workload.
- At least one funded provider account supported by your deployment configuration,
  with the permissions required to resell its services and serve third-party requests.
- Acceptance of the current Miner Terms for your hotkey and network.
- Your local miner hotkey file. No invitation file or `MINER_TOKEN` is needed.

The downloads and public worker images do not require registry credentials.
`init` proves hotkey ownership, verifies finalized subnet membership on the server,
and automatically downloads the signed deployment configuration. The CLI checks
its pinned coordinator signature. The deployed worker must then pass exact
image/TEE attestation before provider keys are enabled. Downloading the CLI alone
does not register or activate a miner, and no coldkey transaction is signed.

### 1. Check your hotkey

```sh
everycli register-hotkey --wallet my-miner --hotkey default
```

This reads the local hotkey's public address, checks the pinned chain genesis,
and verifies SN117 membership at a finalized block through the Bittensor RPC.
It records the UID and local keyfile path, never a seed. If you already registered
elsewhere, use `--hotkey-ss58 YOUR_SS58_ADDRESS` instead; no local wallet or
`btcli` is needed for this public lookup. Local signing still requires your
hotkey file during `init`.

If the hotkey is absent, the command exits unsuccessfully and, when wallet names
were supplied, prints the `btcli subnet register` command for you to run yourself.
It never creates a wallet, pays registration fees, or signs an on-chain transaction.
This membership check is not proof of ownership or coordinator admission.
For testnet SN566, pass `--network testnet` to each command; networks are not sticky.

After checking your hotkey, run `everycli terms` to review the Miner Terms.
Interactive enrollment asks you to accept them before contacting the coordinator.
The setup wizard asks before saving keys. For unattended setup, explicitly accept
the displayed version with `everycli terms --accept-terms 2026-11-04` in the same
profile. `--yes` alone does not accept terms. See [the acceptance guide](docs/miner-terms-acceptance.md).

### 2. Set your API keys

```sh
everycli set-api-keys
```

The CLI prompts for Phala Cloud and supported generation providers with hidden
input. Enter skips a provider or keeps its existing key. You need a funded Phala
account and at least one release-approved generation provider, not all ten.
Keys are saved in an owner-only local profile (`credentials.json`, mode `0600`);
you do not need to create or maintain a `.env` file. Local storage is not encrypted
at rest. Never commit the profile or share its contents.

To change just one provider, or remove a locally saved key:

```sh
everycli set-api-keys --provider minimax
everycli set-api-keys --provider phala
everycli remove-api-key --provider fal
everycli providers
```

Provider names: `phala`, `fal`, `minimax`, `openrouter`, `bfl`, `replicate`,
`google`, `runway`, `luma`, `elevenlabs`, `vivix`, `kling`. For automation, pipe a secret manager's
output into `everycli set-api-keys --provider NAME --stdin`; never put the
key itself in command arguments or shell history. `--json` never enables prompts.

Saving or removing keys is local-only. To apply saved generation keys to an
already activated worker, run `everycli apply-api-keys`. This asks for
confirmation, drains work, refuses to restart while jobs remain, checks the
reviewed workload, and encrypts credentials to its pinned key. Wait for fresh
post-restart admission, then run `everycli resume`. Only providers allowed
by the signed deployment can be applied. At least one must remain configured;
if retiring the last provider, stop the worker instead. Removing a local key
does not revoke it at the provider—revoke leaked credentials there immediately.

### 3. Initialize and deploy

```sh
everycli init
everycli doctor
everycli deploy --max-hourly-usd 0.06
everycli status
```

`init` reuses the hotkey path recorded in step 1 and the saved API keys. If you
used the public-address lookup, also provide `--wallet my-miner --hotkey default`
or `--hotkey-file FILE`. Existing automation can still use `--secrets-file FILE`
to import an owner-only dotenv file; omitted credentials are preserved. The import
does not execute shell expressions. Public-image deployments never send registry
credentials, even if stale registry keys exist locally.

`doctor` can report that no workload is deployed
before the initial `deploy`. Review its diagnosis rather than treating every
pre-deployment warning as an installation failure. The hourly ceiling is an
example; deployment is refused if the quoted compute rate exceeds it.

After a new miner's `init`, `status` shows `phase: not_deployed` and a null local
`appId`; the coordinator has no attestation, heartbeat or active model offer yet.
Continue with `deploy` above, review the hosting quote, and follow the staged
activation steps below. `doctor` stays `ok: false` until the miner is ready to
serve; initialization alone does not start mining. Older CLIs may show
`Phala workload: invalid_string` for this missing deployment ID—it does not mean
your Phala credential is invalid. If the coordinator already has a real workload
app ID, use the original management profile instead of deploying a duplicate.
Preserve interrupted deployment records and run `everycli reconcile` before retrying.

Cloud errors identify Phala and report safe HTTP or transport reasons, without
guessing that every failure means an invalid key or insufficient balance. A
connection error can include TLS failure; it is not proof of an authentication
problem. The CLI connects directly (proxy environment variables are not used).
After any uncertain deployment failure, inspect `status` and use `reconcile`
before retrying; an error response or timeout is not proof that no VM was created.

If `status` or `doctor` reports **No local miner profile found**, connect on that
device with `everycli init --wallet my-miner --hotkey default`. This is a local
setup state, not proof that the hotkey is unregistered on-chain. Profiles belong
to the current OS user, network and `--state-dir`; use the same selection as
before if already initialized. Missing credentials, invalid files and unsafe
permissions are reported separately. Do not delete an existing profile or deploy
another worker merely to restore status access. `--json` retains structured
diagnostics; an incomplete or unreadable profile exits with code 2.

`--wallet my-miner --hotkey default` reads
`~/.bittensor/wallets/my-miner/hotkeys/default` locally. Alternatively, use
`--hotkey-file /absolute/path/to/hotkey` instead of those two options. The current
reader supports an unencrypted sr25519 wallet JSON containing `secretSeed`;
the file must be owner-only. Encrypted keyfiles are rejected rather than silently
decrypted or uploaded. Never paste a seed into command arguments.

The hotkey signs separate, revocable console and worker authorizations. New v2
authorizations do not expire **when the signed worker deployment explicitly
enables `hotkeyDelegationVersion: 2`** after coordinator and worker upgrades.
Until then, the CLI preserves compatible v1 authorizations and enforces their expiry.
The UI omits expiry cards; a CLI upgrade alone cannot remove an existing signature's expiry. Only the
worker's restricted delegate is sent through Phala's encrypted environment;
the hotkey and console delegate stay on your computer. This does not sign a
blockchain transaction or access your coldkey. Short-lived request proofs,
onboarding challenges and TEE sessions still expire. Revoking the hotkey's
coordinator key version invalidates its delegates. Legacy v1 delegates retain
their signed expiry: after a compatible signed worker update, migrate with `everycli init` using your hotkey, then
`everycli apply-api-keys` to install the new worker authorization. Check fresh
attestation before resuming. Updating the CLI alone does not change a running VM.

### Worker labels, discovery and troubleshooting

```sh
everycli offers                     # Signed catalog; pre-setup discovery needs coordinator support
everycli label --name "studio-worker-1"
everycli status
everycli health
everycli logs                       # Bounded structured worker events
```

Labels belong to the selected local profile (`--state-dir`); they do not rename
the signed Phala VM or change attestation. Use one management profile per worker.
Catalog work values are not guaranteed earnings, provider prices, or alpha payouts.
Logs never enable public logging and omit raw boot logs and secret-bearing URLs;
use the authenticated Phala console for private/boot logs.

Phala validation failures include its bounded, redacted reason, field path and
request ID when available. New deployments omit the obsolete `tproxy_enabled`
creation parameter when `gateway_enabled` is explicit. The signed configuration
and expected compose hash remain unchanged, and the returned hash must still
match before a VM is committed. Existing VM updates are unchanged.
After a previously rejected deployment, run `everycli reconcile` in the original
profile before retrying `everycli deploy`. Keep the profile and operation journal.

### Stop billing and uninstall

```sh
everycli stop                       # Drain active work, then stop compute
everycli stop --force               # Emergency stop; coordinator may be offline
everycli delete --app-id EXACT_APP_ID # Irreversibly remove this VM and its storage
```

Emergency stop can lose already-paid in-flight work. Stop does not delete storage.
Deletion requires the exact app ID and confirmation, verifies the signed
VM identity, and never deletes other resources. After deletion, confirm removal
and final charges in Phala Billing. Provider subscriptions and other VMs are separate.
An uncertain operation is journaled; do not deploy a duplicate or delete the profile.

If you deleted the VM in Phala and an interrupted deployment reports
`preparation_recovery_conflict`, check the Phala workspace, then run
`everycli reconnect` with the original profile and hotkey. The CLI checks the
coordinator binding and the cloud inventory before asking you to confirm
retirement. It can also recover after an operator has already released the
binding. It archives the old deployment record and retains saved API keys.
Run `everycli doctor` and review a new `everycli deploy --max-hourly-usd LIMIT`.
If the create request may already have been sent, use `everycli reconcile`
to establish its outcome first.

### Move management to another computer

Initialize the same hotkey and configure a Phala **workspace API token** for the
account hosting your worker. `everycli status` lists matching cloud workloads.
To permanently replace one, use `everycli delete --app-id EXACT_APP_ID`, then
repeat that command until it reports `deleted`. Deletion progress is saved locally;
a timeout is not proof of removal. Then use `everycli deploy --max-hourly-usd LIMIT`.
The new VM must pass fresh attestation and activation before accepting work.
Existing model offers remain unchanged. This replaces the VM; it does not import
the old computer's management profile. Never delete a worker you intend to keep.

The same flow is available in `everycli ui` as **Delete and deploy again**.
Both permanent deletion and new hosting charges require confirmation.
The UI checks API keys with free read-only requests before saving: rejected keys
are not saved; inconclusive checks save with an explicit warning. Restricted
generation keys may not permit account queries, so this is not a generation test.
Worker names can be shortened in the display or renamed locally without changing
the signed VM identity.

To uninstall, first stop/delete every managed VM as appropriate, then run
`everycli auto-update --disable`. Locate the installed executable with
`command -v everycli` and remove that exact file (normally `~/.cargo/bin/everycli`).
Optionally remove its adjacent `everycli.rollback` backup and the installer-added
shell PATH line if nothing else uses it. Keep your wallet and management profiles
until all cloud billing is confirmed ended; uninstalling the CLI does not stop VMs.

CLI updates validate the downloaded executable before swapping it in and keep
the previous executable as `everycli.rollback` beside it. Source-built binaries
are not self-replaced; rebuild from source or explicitly reinstall the official
distribution. CLI updates and worker updates remain separate operations.

Older token-based deployments remain compatible until explicitly migrated.
Simply deleting a token from an old profile will not migrate it: the coordinator
binding, deployment configuration, and worker image must all support hotkey auth.

Activation happens in stages. Check `status` and `doctor` between them; do not
run through admission failures or repeatedly retry an uncertain deployment.
Workload attestation is automatic, not a manual approval request. If activation
cannot continue, the CLI identifies the failed check: pending or rejected
verification, stale attestation, an unavailable session, a missing heartbeat,
clock skew, a disabled miner, or a workload/profile mismatch. Follow that
diagnostic rather than deploying another VM. Provider keys stay protected by
the same attestation and workload-binding checks.

```sh
# Once status shows accepted attestation:
everycli activate
# After fresh post-restart admission:
everycli resume
everycli offers
# Example: offer one enabled model at a 10% discount:
everycli offer --model studio/fal/minimax/h3-max-turbo/text-to-video --discount-pct 10
everycli earnings
```

`resume` permits work but does not create a model offer. Choose an available
model from `offers`, then submit your bid. The model above is an example, not
a guarantee that it is enabled for every deployment.

`--max-hourly-usd` is a **compute-rate ceiling, not a total spending budget**
(greater than 0 and at most 100 USD per hour).
Storage is extra and may remain billable after shutdown. There is no automatic
total-budget cutoff in this CLI. Provider bills do not decrease when you discount
your mining offer; traffic and earnings are not guaranteed.

### Pause or stop

```sh
everycli stop --drain-only  # Stop accepting new work; keep hosting running
everycli stop              # Request shutdown when no active jobs remain
everycli reconcile         # Check whether the requested operation completed
```

If jobs are still active, `stop` returns a draining status and leaves the VM
running. Wait for those jobs to finish, then run `stop` again; it does not
schedule a later shutdown automatically.

Shutdown does not delete the VM or its storage. Check Phala Cloud for retained
resources and ongoing charges. To restart the saved workload, use
`everycli start --max-hourly-usd 0.06`, check admission, and resume when ready.

### Command reference

| Command | Purpose |
| --- | --- |
| `ui` | Local browser page: setup guide, status dashboard, offers, keys and worker actions (127.0.0.1 only) |
| `setup` | Guided initial deployment with explicit confirmation; `--continue` reprints a read-only post-deployment checklist |
| `register-hotkey` | Check finalized subnet membership and record the public identity; no chain transaction |
| `set-api-keys` | Privately prompt for all keys or one provider; save locally |
| `remove-api-key` | Remove one local credential after confirmation; does not revoke it remotely |
| `apply-api-keys` | Explicitly drain and apply saved keys to an activated, reviewed worker; fresh admission required |
| `init` | Verify deployment configuration; sign local hotkey delegations and store credentials |
| `health` | Color-coded readiness checklist; `--json` for scripts; exit 0 only when all checks pass |
| `status` | Deployment, routing, offers and job activity tables; `--json` for full fields |
| `doctor` | Detailed diagnostics for readiness, admission, routing, and cloud state |
| `providers` | Show credential presence and signed-release permissions, never key values |
| `balances` | Show USD balances and native Vivix W credits; `--publish` syncs private snapshots |
| `offers`, `offer` | Inspect, set, or withdraw a revision-checked model bid |
| `offer-batch` | Review and apply multiple model bids atomically; no automatic retry |
| `jobs` | Individual attempts with filters/pagination; `--summary` for all-time model counts |
| `earnings` | Work/review accounting and estimated exposure, separate from unmeasured actual income/costs; no payouts |
| `deploy` | Create a pinned workload with provider credentials disabled |
| `activate` | Release encrypted provider keys only after fresh admission |
| `resume` | Permit new work after post-restart admission |
| `stop` | Drain; request shutdown only when idle. `--drain-only` keeps hosting running; `--force` permits emergency shutdown that may interrupt paid work |
| `delete` | Permanently remove the verified VM and storage; requires `--app-id ID` and confirmation; repeat to check completion |
| `logs` | Read bounded, sanitized structured worker events |
| `label` | View the local display name or change it with `--name NAME`; never changes the signed VM identity |
| `start` | Restart the saved stopped workload, with a reviewed hourly ceiling |
| `update` | Upgrade the CLI executable only; `--check` checks without installing |
| `worker-update` | Discover and install a signed update on the existing VM, then restore its accepting/paused state; `--check` is read-only; `--abort` cancels an unfinished update and keeps the running worker |
| `worker-auto-update` | Opt-in offline supervisor: read remote status, `--enable` enrolls after consent, `--disable` stops automatic stages without stopping VM billing |
| `reconcile` | Settle uncertain operations from observed cloud/coordinator state without replaying paid cloud mutations |

Mainnet SN117 is the default. Use `--network testnet` for SN566. Default state
paths match the original CLI: `~/.config/everycli-mainnet117` and
`~/.config/everycli`. `--state-dir` selects an explicit profile. Testnet alone
honors `EVERYCLI_DIR`. State directories must be owner-only (`0700`); files `0600`.
Back up an existing profile before switching CLI implementations. Do not operate
the same profile with two CLI processes at once.

Commands accept `--json` for machine-readable output. Lifecycle operations and
offer changes require interactive confirmation or `--yes`; `--json` does not
imply consent. `init` with a local hotkey and saved credentials does not prompt
for confirmation and does not create a paid VM. The optional legacy deployment
file import remains available for existing managed deployments.
Exit codes: `0` success, `2` command errors or unsuccessful checks (including an
unregistered hotkey). Registration, key changes, updates, provider/offer/balance
tables and contextual errors use readable text by default. Other lifecycle
results retain formatted JSON; `--json` always requests compact structured output.

`earnings` shows coordinator accounting, not proof of an on-chain alpha payment.
Reward eligibility, validator weight submission, reveal, and chain emissions are
separate steps. The CLI does not initiate payouts.

## Providers

| Provider | `--provider` | Credential variable (optional file import) |
| --- | --- | --- |
| OpenAI | `openai` | `OPENAI_API_KEY` |
| Google | `google` | `GEMINI_API_KEY` |
| xAI | `xai` | `XAI_API_KEY` |
| MiniMax (direct API) | `minimax` | `MINIMAX_API_KEY` |
| Black Forest Labs | `bfl` | `BFL_API_KEY` |
| Runway | `runway` | `RUNWAYML_API_SECRET` |
| Luma | `luma` | `LUMA_API_KEY` |
| Luma Agents | `luma-agents` | `LUMA_AGENTS_API_KEY` |
| ElevenLabs | `elevenlabs` | `ELEVENLABS_API_KEY` |
| Alibaba Cloud Model Studio (Singapore) | `alibaba` | `DASHSCOPE_API_KEY` + workspace ID |
| BytePlus ModelArk (Singapore) | `byteplus` | `BYTEPLUS_API_KEY` |
| Volcengine Ark (Beijing) | `volcengine` | `VOLCENGINE_API_KEY` |
| Vivix (direct API) | `vivix` | `VIVIX_API_KEY` |
| Kling (direct API) | `kling` | `KLING_API_KEY` |
| Vidu (direct API) | `vidu` | `VIDU_API_KEY` |
| Stability AI (direct API) | `stability` | `STABILITY_API_KEY` |
| VidLab | `vidlab` | `VIDLAB_API_KEY` |
| Higgsfield | `higgsfield` | `HF_CREDENTIALS` (complete key ID and secret, joined by a colon) |
| Kie.ai | `kie` | `KIE_API_KEY` |
| PiAPI | `piapi` | `PIAPI_API_KEY` |
| Revana | `revana` | `REVANA_API_KEY` |
| Fal | `fal` | `FAL_KEY` |
| OpenRouter | `openrouter` | `OPENROUTER_API_KEY` |
| Replicate | `replicate` | `REPLICATE_API_TOKEN` |
| Pika H3 Flex | `pika` | `PIKA_API_KEY` |
| WaveSpeedAI | `wavespeed` | `WAVESPEED_API_KEY` |

The VidLab, Higgsfield, Kie.ai, PiAPI, and Revana adapters each support a five-second, landscape Seedance 2.5 text-to-video job. Higgsfield uses 480p and the other four use 720p. These routes require a compatible signed worker and a coordinator catalog that enables them.

Use the key for the provider serving the contract, not just the model's brand.
For example, a MiniMax model served through Fal uses `FAL_KEY`; the direct
MiniMax adapter uses `MINIMAX_API_KEY`.

Exact base contracts and immutable parameters are in `config/models.json`
and `config/provider-expansion.json`; flexible formats use the Studio registries.
Credential names are centralized in `src/invitation.rs`. Possessing a provider key
does **not** enable a model: the operator must separately approve and price it.

After initialization, check which providers are configured and permitted, then
inspect the available model offers:

```sh
everycli providers  # Reports key presence and permissions, never key values
everycli offers
```

### Sand.ai MAGI-2

MAGI-2 generates 1080p clips lasting 4–30 seconds with audio. In Models or
`everycli offers`, choose the offer for your provider.

| Provider | Offer ID | Reference media |
| --- | --- | --- |
| Higgsfield | `studio/higgsfield/sand/magi-2/text-to-video` | Image, video, audio |
| WaveSpeedAI | `studio/wavespeed/sand-ai/magi-2/text-to-video` | Image, video, audio |
| Kie.ai | `studio/kie/magi-2/text-to-video` | Image, video, audio |
| NanoAPI | `studio/nanoapi/magi-2.0` | Image, video, audio |
| Revana AI | `studio/revana/magi-2` | Image |

All five also support text prompts and opening and closing frames. Install the
compatible signed worker, configure your provider credentials under API keys,
then enable the offer in Models. Higgsfield permits one active MAGI-2 generation
per account.

### Pika H3 Flex

Create a key in the [Pika developer console](https://dev.pika.art/), then add it
from the API keys page in `everycli ui`, or run:

```sh
everycli set-api-keys --provider pika
everycli balances
everycli offers
```

Pika key validation and balance checks are read-only and do not generate media.
The balance shows prepaid API funds, or the remaining cycle allowance when
postpaid billing is active. Account balances may be shared by multiple workers.

The `studio/pika/pika-h3-flex` contract supports 5–15 seconds, native audio,
first/last frames, and image/video/audio references. 480p and 768p are native;
1080p, 2K and 4K are upscaled outputs. Reference mode requires an image or video,
and uses its own output and input-video rates. See [Pika H3 Flex](PIKA.md) for
reference limits and API details. A worker must run a signed release containing
this adapter before it can advertise the contract.

### Kling direct API

Use a current **Kling developer API key**, not a Fal key or legacy access-key /
secret-key pair. Create it in the [Kling developer console](https://kling.ai/dev/api-key).
API resource packs are separate from website subscriptions.

```sh
everycli set-api-keys --provider kling
everycli providers
everycli offers
```

The CLI checks the key with a free, read-only account query before saving it.
The candidate `direct/kling/kling-3.0` contract uses the official Singapore API:
text-to-video, 720p, 16:9, silent single shot, integer durations **3–15 seconds**
(default 5). This contract does not expose references, native audio, portrait,
4K, Omni or Turbo variants; existing Kling-through-Fal contracts are unchanged.
See the [official API specification](https://kling.ai/document-api/apiReference/model/textToVideo).

Saving the key does **not** authorize mining. A signed deployment must permit
`KLING_API_KEY`, and the coordinator needs independently reviewed direct-API
pricing and an attested, live-tested worker image. Until then the model remains
a candidate, not an offerable live route. CLI installation alone does not change
running workers; use the approved worker update when available.

`everycli balances` reports Kling USD balance as **unsupported**, never zero.
Kling's [resource-pack query](https://kling.ai/document-api/api/assets/account-usage)
reports quantities with up to a 12-hour delay, not verified live USD funds.
Check packages in the developer console. Explicit billing refusals are handled
separately from moderation; lost submission responses are never blindly retried.

### Vivix W1.2

The Studio HD contracts support 1080p and 2K for five to fifteen seconds.
Standard uses `studio/vivix/vivix-w1-hd`, Fast uses
`studio/vivix/vivix-w1-fast-hd`, and Ultrafast uses
`studio/vivix/vivix-w1-ultrafast-hd`. Vivix calls 2K `1440p` in its API.
When your profile offers the compatible signed worker, run
`everycli worker-update`, then use `everycli offers` to review the HD models
available to your Vivix account before choosing a bid.

Run `everycli update` first. Updating the CLI does not enable W1 on a deployed worker.

Save your **Vivix API key**, not a Fal or OpenRouter key:

```sh
everycli set-api-keys --provider vivix
everycli providers
everycli offers
```

The worker adapter uses the direct `api.vivix.ai` API. Its model contract is
`direct/vivix/vivix-w1`: text-to-video, 720p landscape (16:9), with audio,
and integer durations from 5 to 15 seconds (default 5). Existing W1 samples
encode at 1264x720; the output contract accepts that size as well as 1280x720.
The seed is sent in
the request envelope. Image/audio references and first/last frames are **not**
part of this miner contract; `vivix-w1-fast` and `vivix-w1-ultrafast` are not
aliases for it. See [Vivix's API documentation](https://docs.vivix.ai/video-generation/world-video-generation).

This is a **candidate contract**, tested with synthetic responses, not a claim
of live mining availability. The coordinator must add matching contract/pricing,
allow `VIVIX_API_KEY` in its signed deployment, and admit the new worker image
before it can route W1 jobs. Existing signed deployments are not modified by
saving the key. `providers` distinguishes a saved key from a release-permitted key;
`offers` is the source of truth for available mining models. Updating everycli
alone does not update a deployed worker.

For an existing miner, use the original management profile and run:

```sh
everycli worker-update --check
everycli worker-update
```

The command fetches a compatible signed package for your miner and app automatically: no
manual JSON download. After one confirmation it drains current jobs, updates the
same VM, waits for verified attestation, reactivates previously enabled keys,
waits for fresh post-restart attestation, and restores the previous accepting or
paused state. A paused miner stays paused. Existing offers and discounts are
unchanged; newly available models still need their own offers. No VM is created
or deleted, no stopped VM is started, and no paid test generation is submitted.

Progress is readable by default; `--json` emits only the structured result.
Non-interactive updates require `--yes`. Waiting is bounded to about ten minutes;
rerun the same command with the same profile to continue a saved update. A lost
cloud commit or key-activation response is not blindly replayed. An interrupted
`update_provision_intent` is recovered too: the CLI verifies the exact old VM is
still running the original signed configuration before retrying preparation.
Preparation only caches a candidate; committing/restarting is a separate operation.
Run `everycli reconcile` to perform that read-only cloud verification explicitly.
A genuinely different VM/configuration still fails closed. Keep the profile and journal.
The OS releases the operation lock after a process exits or crashes; a leftover
lock file alone does not block the CLI. Never delete it to bypass a live operation.

`everycli worker-update --abort` cancels an unfinished update. It
settles any recorded cloud step from what Phala and the coordinator actually
report (never by repeating a request), keeps whichever signed release the VM is
running, closes the saved update journal and prints what it did and what to run
next. It never resumes paid work by itself. With nothing in progress it says so,
changes nothing and exits 0. If the signed release expires mid-update, the
command stops with `release_expired`: before installation run `--abort`, then
`worker-update` again to fetch a fresh release; after installation rerunning
finishes the update.

`everycli reconcile` (also run automatically by `worker-update`) now settles:

- an interrupted key activation (`activate_intent`): if the running worker
  attested after the request and advertises a model backed by a released key,
  activation is confirmed and `resume` is next; otherwise the profile returns to
  its last known-good phase and `activate` (or `apply-api-keys`) can be run again;
- a worker update Phala definitively rejected (HTTP 4xx): the unchanged worker is
  restored locally and work stays paused until `resume`.

A commit whose response was lost still waits for Phala (`update_not_observed`);
if the VM keeps the previous release, `worker-update --abort` restores it, and a
later `reconcile` adopts the update if Phala applies it after all. The hidden
`everycli miner update` alias still works but prints a deprecation notice; use
`everycli worker-update`.

If no compatible package is published, the command says so and changes nothing;
that is not a claim that all providers are already supported. The advanced
`everycli worker-update --release FILE` path remains available and retains its
manual reconcile/activation steps. Do not redeploy a second VM or edit signed
configurations to enable a key. Provider submissions are never automatically
retried after an ambiguous response, preventing duplicate billable jobs.

`everycli balances` reads Vivix's read-only `/v1/balance` endpoint
and displays **W credits**, not A credits or an inferred USD amount. The endpoint
is undocumented: a missing/duplicate W entry, changed response shape or request
failure is `unavailable`, never an invented zero. Workspace IDs and raw responses
are not published.

Update both components with `everycli update` and `everycli worker-update` from
the original management profile. The updated worker checks deployed provider
balances once per minute and sends signed, attested telemetry. The coordinator
excludes a provider with a fresh confirmed non-positive balance (W credits for
Vivix, USD for Fal/OpenRouter/BFL/Runway), including a recheck before issuing a start grant.
This is **zero-only gating**: any positive balance remains eligible; it does not
compare the balance with the requested job's cost. A credits cannot fund W1.
Stale, unavailable and unsupported results are not assumed to be zero. This
is not a guarantee against concurrent spending on the same provider account.

## Tests

For contributors only; miners installing a release do not need a compiler or
to run these checks.

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

Tests use synthetic keys and in-memory transports, not live accounts or paid
generation. They cover original cross-language signature/encryption fixtures,
all 45 original contract hashes plus the Vivix contract and adapter mappings, credential isolation, nonce binding,
stable completion receipts, ambiguous submission recovery, durable cloud intents,
admission, lifecycle commands, bids, filesystem security, and fail-closed startup.

## Worker releases and security

Duration-capable workers can serve every whole-second duration offered by Studio
for H3 Max/Turbo (up to 15 seconds) and Seedance 2.5 (up to 30 seconds).
The model offer remains quoted per base five-second clip: job value and provider
budget scale with the requested duration, and the same discount applies.
Other supported-model, resolution, aspect-ratio and reference restrictions still
apply. Older workers continue receiving only their original fixed-duration jobs.
This requires updating the **deployed worker**, not just the CLI.

CLI downloads and deployed worker images are separate releases. Updating the CLI
does not change the image selected by your deployment configuration.

`config/release.json` pins the SN117 coordinator and chain. Self-service setup
selects the approved digest-pinned worker automatically; miners do not build an
image or supply registry credentials. A locally modified image is not automatically
admitted. Unknown OS measurements or KMS CA identities fail attestation rather
than being trusted on first use. The KMS runtime probe can vary between boots;
the coordinator still verifies the hardware configuration binding and complete
boot transcript. Phala remains the trusted KMS operator; see [SECURITY.md](SECURITY.md).

The worker never receives your hotkey private key. The CLI reads the hotkey only
to sign scoped authentication, never to move funds. Keep hotkeys, credentials,
and private state out of Git. See [SECURITY.md](SECURITY.md) for security guidance,
[COMPATIBILITY.md](COMPATIBILITY.md) for protocol details, and
[RELEASING.md](RELEASING.md) for maintainer release procedures.

## License

Licensed under the [Apache License, Version 2.0](LICENSE).
See [LICENSE-NOTICE.md](LICENSE-NOTICE.md) for third-party licensing guidance.

### More video models

HeyGen Video, Gemini Omni Flash 1.1, and Vidu Q4 Preview use the Fal worker adapter. See [supported inputs and setup](VIDEO-MODELS-v0.7.4.md).

See [OpenRouter video routes](OPENROUTER.md) for supported overlaps with Fal and worker upgrade requirements.

Model-list updates for compatible provider adapters can be delivered by a signed coordinator catalog after the one-time compatibility worker update. See [model catalog refresh](docs/worker-model-catalog.md) for supported changes and rollout.
