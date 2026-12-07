# everycli v1.3.6

One compatible miner can handle up to **10 generation jobs across providers**. The coordinator negotiates capacity with each worker. Older parallel workers can use five slots, and serial workers can use one.

**Fal defaults to two concurrent jobs per miner.** Run `everycli fal-concurrency` to see the setting. Use `everycli fal-concurrency --limit 5` to change it to five, or choose any whole number from one through five. Verified provider account and model limits still apply across miners that share an account.

Offer changes now fetch pricing and revisions for just the selected contracts. This release also supports Vivix W1.2 HD contracts and verifies Google Files references with either supported SHA-256 representation.

Run `everycli update` for the CLI and `everycli worker-update` for the ten-slot signed worker when offered. Reopen `everycli ui` if it is already running.
