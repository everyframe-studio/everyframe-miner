# Kling 4.5 Preview through Fal

The miner contract is `studio/fal/kling/v4.5-preview/text-to-video`. It uses your
Fal account. You can offer it independently of Kling 4.0. A bid for either
version applies only to that version.

| Setting | Supported by this contract |
| --- | --- |
| Duration | 3–45 seconds, in whole seconds |
| Output | 480p Draft or 1080p |
| Text aspect ratios | 16:9, 9:16, 1:1, 4:3, 3:4, 21:9 |
| Frame guidance | First frame, last frame, or both. The source frame controls the shape. |
| Frame files | JPEG, PNG or WebP, up to 30 MiB per file, each side at least 300 pixels, aspect ratio from 2:5 to 5:2 |

Studio applies its usual 12 MiB image upload limit before it prepares frames.

A prompt is required. English text can use up to 52,000 characters, other
text up to 22,000. Mixed text shares the same budget. The worker sends a
single prompt and omits the seed, audio switch and generic reference arrays.

Fal lists Draft at $0.049 per output second and 1080p at $0.197 per output
second. Five seconds therefore cost $0.245 or $0.985 respectively before any
provider discount. The worker delivers the requested result. It never orders
the separate paid draft conversion. Review your account terms and the
coordinator quote before setting a discount.

Once the signed worker with this adapter is available, check your worker
version and open **Models** in `everycli ui`. Use **Not offered** to review
the new contract. A compatible worker, an enabled Fal key and a current
offer are all required to serve it.

Fal published the [text contract](https://fal.ai/models/kling/v4.5-preview/text-to-video/api)
and [frame contract](https://fal.ai/models/kling/v4.5-preview/image-to-video/api).
Each page links to the current provider pricing.
