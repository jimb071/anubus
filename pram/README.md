# Parameter RAM (`pram/`)

The desktop app keeps each model's parameter RAM here between sessions: `pram-<model>.bin` (256 bytes, the 68k Macs) and `nvram-<model>.bin` (Open Firmware's NVRAM and the PRAM, the G3 and G4). Every model has its own file, as every real machine has its own chip.

The app writes these files itself, and git ignores everything in this folder except this file. Delete a model's file to start it with fresh PRAM, as zapping the PRAM does on a real Mac. Older builds kept these files in `configs/`; the app moves them here on its first start.
