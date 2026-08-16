# Section ordering

Core preserves the order a Provider declares for that Provider's own sections
(§9.2). That is a real domain signal: music can place Playback above Queue
without Core assigning meaning to either section.

Cross-Provider section ordering is unresolved. Core currently uses Provider
construction order as a deterministic, stable fallback. It is not a semantic
placement rule: there is no second Provider with sections from which to design
one, and adding a comparable weight, rank, or priority would manufacture that
missing policy rather than discover it.
