# Video provider routes

Use `everycli worker-update --check` to check the signed worker for your existing
deployment. If an update is offered, let active jobs finish, run
`everycli worker-update`, then check `everycli doctor` and `everycli offers`.
The worker update uses your existing identity and provider credentials.
A listing alone does not establish access to a paid model or an active bid.

| Provider | Added or expanded support |
| --- | --- |
| Replicate | Kling 4.5 Preview, PixVerse V7 reference input, HappyWan and HappyWan Prime, Veo 3.1, Lyria 4 audio |
| Runway | Kling 4.5 Preview image input, PixVerse V7 reference input, HappyWan and HappyWan Prime text, image and video operations |
| Kie | Kling 4.5 Preview text and image, HappyWan and HappyWan Prime text, frames, reference, edit and extend |
| Kling | Kling 4.5 Preview text, first frame or a start and end frame |
| VidLab | Kling 4.5 Preview |
| WaveSpeed | HappyWan and HappyWan Prime, including extension, motion control and talking avatars, and FLUX 3.1 Video reference input |
| fal | HappyWan and HappyWan Prime text, image, reference, edit and extend |
| Pika | HappyWan Prime text, image, reference, edit and extend |

## Check an offer

Review the exact contract ID, mode and provider in `everycli offers`. A bid on
one provider does not create corresponding bids on the others. When using
automatic offers, review your saved rules before updating. For example, the
Replicate Preview contract is `direct/replicate/kling-4.5-preview`. It accepts
480p drafts and 1080p output. A last frame requires a first frame.

Each provider has its own supported inputs. PixVerse V7 reference jobs on
Replicate support images and audio with visual input. Runway can also take
video references. An unsupported input must not be dropped to make a job fit.

HappyWan and HappyWan Prime have independent bids. For jobs with video inputs,
review both the source and output duration before setting a discount. A catalog
example is a reference amount. The job quote uses its actual settings.

Kie bills both input and output video seconds for HappyWan. The Prime tier
uses a different rate for reference footage. An edit uses the source clip's
duration for its estimate. A Kling draft and its later conversion are separate
charges. Each Kling Preview request here creates just one output.
