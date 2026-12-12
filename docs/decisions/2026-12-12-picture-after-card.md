# A picture may arrive after its card

- **Date:** 2026-12-12 (first appeared in the foundation; the log was started 2026-12-12)
- **Status:** in force
- **Governs:** §10, [10-cards.md](../foundation/10-cards.md)

## The rule

**Decision — a picture may arrive after its card, into a place the card already has (refines "width and shape are reserved from the declaration" for an image that is still being fetched).** A card that declares a Visual declares where the image file will be, not only where it is. The file may not exist yet: the card is shown at once, in its final shape, with an empty well, and the Frontend looks for the file each time the card is painted, so it fills the well when it lands. A file that is there and cannot be read stays a glyph, as before; the two are told apart by the file existing. The Provider that declared the path is told by its Integrator when the file lands, through the lease the listing already holds (§6.2, §7.1), and the re-run it causes returns the same cards: nothing about a card's shape changes, only what is drawn in its well.

## Why, evidence, and when to revisit

*Evidence:* a video search measured ~0.9 s for the results and ~0.4 s more for eight pictures; holding the cards for the pictures was a quarter of the wait, for the part of the card that is least needed to choose by. The Frontend already decoded on its own thread and drew an empty well; what it could not do was find a file that was not there at the first paint, because it remembered that as a failure. The tests `a_picture_that_is_not_there_yet_is_asked_for_when_it_is` (wayland) and `cards_are_shown_before_their_pictures_and_keep_their_shape_when_they_land` (core) hold it. *Revisit if* a Frontend cannot keep a well empty, or a picture's size is not known before it arrives.
