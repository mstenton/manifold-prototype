# Sightings and things (experiment)

Not part of the model yet. It departs from §3.2, where an item has one emitter
and an identity unique only within it. The foundation is updated once this has
survived use.

## The problem

A source reports what it saw, which is not always what the thing is. The files
source sees `track.flac` and cannot know it is a song. A desktop shortcut is
really a game. The same thing then appears once per source.

## The idea

- A **sighting** is what one source reports.
- A **thing** is what the user sees as one card. Sightings join when they share
  an exact identity key (a path, a launch link).
- Each sighting is **raw** (says where something is: a file, a shortcut) or a
  **recognition** (says what it is: a song, a game). A source declares this
  about its own items and never names another source.

## Which leads

1. Where you asked wins. In `@files` only files answer, so nothing joins.
2. Otherwise a recognition leads over raw sightings.
3. Two recognitions of one key: do not guess.

No configured ordering of types: it grows with every pair and needs editing for
every new source.

## Held firm

- **"Is" joins, "has" links.** A game *is* its launch link and *has* an install
  folder. Joining on "has" would chain unrelated things together.
- No hierarchy of kinds (§16).
- Actions stay tied to the sighting they came from and say so ("Delete file"),
  so an action's subject is never in doubt (§5.13).
- Join only what a search already returned. Nothing extra is asked for while
  typing.

## First version

Built: songs over their files, games over their shortcuts. A hidden sighting's
actions are offered on the leading card, except its default, which the leader's
own default replaces.

Not built:
- Rule 3. Two recognitions stay two cards.
- Albums and folders. An album is not reliably a folder.
- Windows, install folders and other "has" links.
- Showing what Enter will do.

## To watch

- Is dropping the hidden sighting's default ever a loss?
- A path reached through a symlink will not match. Stays doubled, which is the
  safe failure.
- A file matching the query when its song does not is shown on its own.
- Repositories and their directories are the likely next case.
