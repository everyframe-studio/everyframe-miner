# Automatic offers

Automatic offers use provider price checks to adjust bids for models you explicitly
select. The feature is off by default. Your worker performs the checks, so it
continues when the dashboard or your computer is closed. Manual offers remain
available for every supported provider.

In **Models → Automatic offers**, configure Fal or OpenRouter and enter your
maximum discount, cost buffer, rolling 24-hour estimated USD limit and per-job
estimated USD limit. **Preview prices** checks supported models with a saved key
without changing offers or generating media. Only models with fresh, complete
prices that pass your limits appear in the selection list; the preview explains
why other models are excluded. Select individual models or **Select available
models**, then use **Review and enable** to review the exact scope and limits
before saving the policy. Changing limits requires another price check. A failed
or expired check cannot be used to enable a policy. Existing offers and saved
policies remain unchanged until you explicitly save a change.

The terminal also allows a policy to start paused when a verified price exceeds
its limits. It can activate when a qualifying lower price appears. Missing or
incomplete prices cannot be treated as free generation.

The maximum discount is a ceiling. The cost buffer is a percentage added to an
estimated provider cost; it is not a guaranteed profit margin. The coordinator
admits each job only when its settings-specific estimated cost fits the policy.
Automatic offers use the deepest discount permitted by your reviewed ceiling
and cost buffer. Manual new offers still default to 0%. The policy does not change the network's base reward schedule.

The same actions are available in the terminal:

```sh
# Read policies, paused reasons and recent changes.
everycli auto-offers

# Example limits only: choose amounts appropriate for your own account.
everycli auto-offers --preview --provider fal \
  --models studio/media/fal/xai/grok-imagine-image \
  --max-discount-pct 20 --buffer-pct 20 \
  --max-daily-usd 1 --max-job-usd 0.10

# Use --enable instead of --preview to review and save the policy.
# This requires current Miner Terms acceptance.
everycli auto-offers --disable --provider fal
```

No scope or spending limit is chosen automatically. USD limits accept at most six
decimal places. Maximum discount accepts 0–99.9%, including 0%. Read-only status and
previews do not require accepting new terms; enabling does.

## Price sources

- **Fal:** normal generation-key pricing and unit-price estimate endpoints. Account
  pricing returned by those endpoints is used. Only reviewed billing units are
  eligible. A zero-price compute placeholder is not a free generation quote. Jobs
  with extra reference/input components whose current price is not supplied by the
  API pause under automation; their manual offers remain available.
- **Fal video:** fal quotes one per-second (or per-token) price for each endpoint,
  for the model's lowest resolution. Your worker checks the text-to-video,
  image-to-video and, when the contract supports references, reference-to-video
  endpoints separately. Each job is
  estimated with the endpoint it will use, scaled to its resolution and length. A
  promotion on text-to-video therefore does not lower the estimate for a job with
  reference images when the reference endpoint is not discounted. An endpoint without
  a usable price pauses only the jobs that need it.
- **OpenRouter:** the public video-model catalog. The policy checks all relevant
  reviewed resolution, audio, token and reference components and uses a conservative
  upper ratio for the requested settings. Private discounts absent from that catalog
  are not assumed. A new unrecognized billing component pauses automation.

Normal generation keys stay in their existing local profile and attested worker.
No billing, administrative, hosting or hotkey credential is added to the worker.
The policy binds the provider-key fingerprint used for its preview. A different
deployed key pauses automation until you apply the intended key or explicitly review
a new policy. Only fixed-point price observations and a credential fingerprint are reported;
provider keys and raw provider responses are not included.

## Pauses and manual control

Prices refresh about once a minute and expire after five minutes. Missing prices,
provider failures, changed contracts, incomplete billing units and exceeded limits
pause new automatic work. A renewed worker session must supply fresh observations.
These checks happen both when assigning work and immediately before granting a
provider submission. They never change an already-started job's agreed price.

Disabling a policy withdraws only the models it still manages. A manual offer or
withdrawal removes that model from automation. Turning a provider's offers off also
withdraws waiting or paused managed models, preventing automatic reactivation.

The rolling limit reserves estimated exposure before submission. Uncertain and
possibly billed failed submissions keep their reservation; only proven non-submission
releases it early. Disabling/re-enabling or renewing a session does not clear
exposure. After an unconfirmed policy request, read `everycli auto-offers` before
another change; the CLI never blindly replays it.

These are estimated limits for jobs admitted under this policy, not a provider-side
billing cap. Manual offers, other account use and hosting are excluded. Provider
prices can change after a check. Work value is accounting and an alpha-value target,
not cash received, a fixed USD payout or guaranteed profit. Provider permissions and
commercial arrangements remain the miner's responsibility under the Miner Terms.

## Upgrade and availability

Automatic offers need the latest everycli and a matching signed worker. Update the
CLI, reopen the UI and run `everycli worker-update`, then configure the policy
explicitly. Fal video models appear only after this update. Updating never opts
existing miners into automatic offers. Older workers and manual offers keep their
existing behavior.

## Fixed discount for newly supported models

In the Models dashboard, select **Default offers for new models**, choose a provider and review the discount. The equivalent terminal commands for a 5% Fal discount are:

```sh
everycli auto-offers --new-models --enable --provider fal --discount-pct 5
everycli auto-offers
everycli auto-offers --new-models --disable --provider fal
```

Enable the rule while your worker is online and reporting its supported models. The worker’s reported models, including temporarily unavailable ones, form the starting list. If the worker reports none for that provider, the current authorized provider catalog forms the starting list. As the worker gains support for additional authorized models from the provider, the coordinator publishes a bid at your chosen discount once pricing and model readiness checks pass. The worker's regular price-plan check runs with the dashboard closed. A worker update may be needed to support a particular model.

Each bid is created once. You can edit or withdraw it with the usual offer commands. Updating the default affects future bids. Disabling it stops new bids and keeps existing ones. Re-enabling starts from the worker's current list. These fixed discounts use ordinary offers and have no automatic pricing buffer or per-policy spend cap.
