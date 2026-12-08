# everycli v1.3.8

Eligible HappyWan jobs can run longer when the worker and coordinator negotiate an extended generation deadline. Across providers, a finished job can request a separate window to retrieve and upload its output.

After an interrupted upload, the worker checks whether the coordinator already received the file. It can cancel its own incomplete transfer, honor the coordinator’s retry interval and continue delivery without starting another generation.

Run `everycli update` and then `everycli worker-update` on your miner profile. Reopen `everycli ui` if the dashboard was open.
