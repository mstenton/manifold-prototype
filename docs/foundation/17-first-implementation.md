> **Manifold — Foundation, §17.** Normative on boundaries. See [index](00-index.md) for the section map and the authority rule.

---

## 17. First implementation

The model has never been tested on its own terms; every framework change so far has meant reshaping subsystems built at different times in different styles. The first implementation is deliberately narrow, and comes in two stages because no single domain exercises the whole model.

### Stage one — Files

Files is the domain with the most touch points and the heaviest real use. It exercises containers and drill-in, multi-select with facet intersection, references, attributes, argument resolution through copy-to-a-directory, confirmation on delete, and premises through a git capability.

**Provider:** files. **Capabilities:** file, text, container, git. **Integrators:** filesystem, git.

The filesystem is the operating system rather than an external program (§5.1), so a files Provider needs no Integrator to emit items. Git is included because it is a real external dependency: a premise that can fail, and a not-installed condition — nothing a filesystem Integrator would have. Git tests what an Integrator boundary must survive, not merely that requests reach one.

**Both Frontends,** plus standard input (§7.2). Render neutrality is only observable with more than one, and stdin proves the §10.2 floor is real rather than aspirational.

### Stage two — Music, and it is not optional

Files leaves the entire live half of the model untouched: leases, subscriptions, bound values, promoted actions, live result sets. That is the novel half and therefore the half most likely to be wrong.

**Provider:** music. **Integrator:** MPD — one protocol, bidirectional, with a native idle mode. **Capabilities:** media, transport, reusing text from stage one.

Stage two is scheduled as part of the first implementation, not deferred behind it.

### Frontend provenance

**Both Frontends are new work. Neither is a port.**

Prior renderer code exists and solves real problems — text shaping and its cache, damage regions, first-frame cost. It is available as *evidence about what is expensive*, and for nothing else. It must not be transplanted, because it was shaped by an older model's vocabulary, and code carried across a vocabulary change brings the vocabulary with it. The double-vocabulary failure this framework exists to prevent (§3.3) is exactly the failure a port reintroduces.

The concrete rule: no mechanism is justified by *"this is how it worked before."* A mechanism is justified by a §5 invariant, a §10 slot, or a measurement against §1.2. If the only argument for a design is precedent, it has no argument.

**The terminal Frontend is built first.** It is the §10.2 floor, so text-safe violations (§10.4) surface immediately rather than being masked by a richer surface. A declaration that cannot render on one line in a terminal is caught at the point it is written.

### Conformance targets

**Stage one**

- Copying four files where one has since vanished, naming the one that vanished — per-member validation (§4.4).
- A Lua file in a git worktree receiving bids from four capabilities, deduplicated by id — §4.3.
- A git action offered only after the worktree premise resolves, having bid on the cheap `path` facet — §6.
- Copy-to-a-directory resolving its argument through the selection arm without the file capability naming a Provider — §11.3.
- Delete requiring confirmation, revalidated immediately before invocation — §11.4.
- The same file reached by typing and by navigating, landing identically — §12.3.
- Manifold's own Controls reachable by typing, with `:quit` dismissing the launcher.
- Every card rendering completely in the terminal on one line, and identically through stdin — §10.2, §10.4, §7.2.
- First frame within budget, measured — §1.2.

**Stage two**

- A context panel that survives a scope change — lease held by the surface element.
- A card with a bound value that updates without reflowing, and releases its lease when scrolled away.
- An action offered and then withdrawn when MPD stops — two checkpoints.
- An unavailable action displaying its reason — §11.1.
- Promoted transport actions in a playback section above a queue section. (The shipped music listing stopped doing this, §11.2; the target stands for promotion itself.)
- A play action that does not dismiss the launcher — disposition.
- A live queue re-running on an MPD event, with the Cursor anchored by identity and ordering unchanged — §7.1.
- Two tracks selected, with queue offered and transport controls withheld — facet intersection over a Subject set.
- Three facets registered and matched, with no Provider carrying a `path`, since MPD's library has none.
