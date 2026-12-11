# Modifier presentation (to come back to)

Not a decision. Records a question raised while building
[declarative-modifiers.md](declarative-modifiers.md), so it is not lost.

## The observation

A committed chip stands for one of two different things, kept in one stack:

- **A position**: scope, container, item, action. Where you are and what you act
  on. Ordered, a path, popped last-first. A stack fits.
- **A condition on the request**: a declarative Modifier. Since the change above,
  Core already holds these as a map keyed by subject (`Conditions`) and composes
  them by intersection, which is order-independent. The stack presents them as an
  ordered list of commitments anyway.

The mismatch shows up as:

- **A superseded chip looks alive.** `#dir #file` keeps both chips; only `#file`
  applies (`Conditions::compose` returns the subjects it overrode, and nothing
  reads it; §5.10).
- **A middle chip cannot be removed.** Removing `#dir` from `#dir #size(>1MB)
  #newest` means popping the two after it first.
- **One condition shows as several chips.** `#size(>1MB) #size(<5MB)` is one range.

## The direction being considered

Present declarative Modifiers as a summary of the request derived from the
composed `Conditions`: one pill per subject, a contradiction visibly a
replacement, overlapping bounds merged into one pill, each pill removable on its
own. Opaque Modifiers (`#running`) stay individual pills. Position chips stay as
they are, and `@scope` becomes a position, not a Modifier (§10.1 says otherwise
today).

## What is not yet known

- **Removal by keyboard.** Backspace on an empty tail could pop the most recent
  Modifier first; reaching one further back needs a design.
- **§12.3 chose stored tokens over text re-resolved each keystroke.** An
  alternative that keeps Modifiers as styled text in the buffer (a superseded
  one struck through in place) lives on the other side of that choice, and the
  reason for it has to be weighed, not assumed away. `shared-modifiers.md` gives
  one: a committed token keeps its meaning however the candidates change. A
  declarative Modifier is self-describing data, which weakens that reason for
  this kind.
- **How a modifier's scope in the stack carries up.** `committed_modifiers`
  collects every Layer's Modifier tokens, and a pending-argument Layer is a
  boundary the picker does not cross (§11.3). Both are wired through the Layer
  stack.
- **Size.** `CommittedTokenKind` is matched in about 30 places across Core, both
  Frontends and several Providers. The Layer code has not been read for this.
- **Terminal Frontend.** Every presentation needs a text form (§10.4); how a
  superseded pill reads in text is open.

## It would reverse

§12.3 (what is committed as a chip), §10.1's sentence that scope addressing is a
Modifier, and the "Backspace removes the last commitment" line in §12. A note
first, then evidence in the same commit as the change (CLAUDE.md, *Authority*).
