# everycli v1.3.7

Miners can now choose a fixed discount for new models from each provider. When your worker gains support for an eligible model and pricing is available, the coordinator publishes its first offer at your chosen discount. This works with the dashboard closed. Existing bids and withdrawals keep their terms.

Run `everycli update`, then reopen `everycli ui`. Under **Models → Default offers for new models**, choose a provider and discount. To set a 5% default for Fal from the terminal, run:

```sh
everycli auto-offers --new-models --enable --provider fal --discount-pct 5
```

Enable the default while your worker is online. Use `everycli auto-offers` to review your settings. To stop creating new Fal offers, run `everycli auto-offers --new-models --disable --provider fal`.

The feature uses the existing worker price-plan check. A particular model may require a newer signed worker before the miner can offer it.
