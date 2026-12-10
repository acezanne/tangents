# MIDI Guide device data

These files are the MIDI Guide dataset, unmodified: every manufacturer folder's `.csv` files
and the dataset's `LICENSE`, nothing else.

- Source: https://github.com/pencilresearch/midi (branch `main`), shown at https://midi.guide
- Commit: 215c64e8d3b33e0b248f62f75531b409a002ea2f
- Fetched: 2026-12-10
- Licence: Creative Commons Attribution-ShareAlike 4.0 International (CC BY-SA 4.0), see
  `LICENSE` beside this file. Device data from MIDI Guide by Pencil Research and contributors.

tangents reads these files at run time to name a "midi out" instrument's parameters. They are
kept as separate files, never compiled into the app and never merged with other data; changes
belong upstream. Your own device files go in `<data>/devices/user/`, in the same format.
