# Where cover art lives

A worked example for §3.2's attribute test ("an attribute is what an action reads to build an invocation"), because cover art is the case that makes the test earn its keep — the obvious-looking answer ("it's an attribute, it's data about the track") is wrong, and it's wrong in more than one way at once.

## Why it isn't an attribute

Run the test: does any action read the cover art to build an invocation? No. Nothing calls out to a program with "here is the album art" as an argument. Copy doesn't need it, Play doesn't need it, nothing does. It fails the attribute test cleanly.

## What it actually is — and it's more than one thing

**Presentation, in the Visual slot (§9, §10).** This is the ordinary case: a card wants to show the album's art next to its title. That's a presentation hint pointing at image data or a path to it, rendered into the slot a card layout reserves for exactly this. It never touches invocation.

**A reference, for action purposes (§13.3).** "Open the full-size cover art in an image viewer" or "copy the cover art file" are real, reasonable actions — but their subject is not the track, it's the *artwork*, which is a different addressable thing with its own path or blob. Modeling this means the track item carries a **reference** to an image item, materialised on demand, and the action targets that materialised item. This is exactly what references are for (§3: "a typed pointer to a related thing, materialised on demand") — it keeps the track item from having to pretend it *is* an image when someone wants to act on the image.

So cover art is never one attribute; it's a presentation hint for display and a reference for anything actionable, and those two uses don't merge into a single field no matter how tempting a single `cover_art: PathBuf` looks at first.

## The unresolved case

Embedded art — a cover image stored inside an audio file's tags rather than as a sibling file on disk — has no path. The reference model above assumes the artwork is itself addressable (has an identity, a provenance, something an Integrator can hand back when the reference is materialised). Embedded art is a blob living inside another file's bytes; there is no filesystem path to hand a reference at, and extracting it means decoding the audio file's tag format, which is domain knowledge belonging to whichever Provider or Integrator understands that format.

Open questions this leaves for stage two:

- Does materialising a reference to embedded art mean synthesising a temporary addressable item (e.g. writing the extracted bytes to a temp path so the rest of the model can treat it uniformly), or does the reference mechanism need to tolerate an item whose provenance can produce bytes but not a stable path?
- Is extraction cheap enough to happen at reference materialisation time (on demand, per §13.3), or expensive enough that it needs the same premise/probe treatment as a world-context fact (§6, §11.1)?
- Does presentation (the Visual slot) need the same answer as the reference does, or can presentation get away with a cheaper, lower-fidelity path (e.g. a thumbnail cache) while actions on the full-size image pay the extraction cost?

None of this is decided. It's recorded here so the first Provider that actually needs embedded art doesn't rediscover the question from scratch.

## What the now-playing panel does

The presentation half only. The music Integrator asks the server for the picture (a cover file, else one embedded in the song), writes it under `$XDG_RUNTIME_DIR/manifold/artwork/`, and the panel's visual is bound to that path. Embedded art therefore has a path for display. The reference half, acting on the artwork, is still open.
