# A worker may hold one credential file

**Governs §15.** The [out-of-process decision](2026-12-12-integrators-out-of-process.md)
listed the only values passed to a network worker at launch. Add one explicit
credential path for an authenticated worker. The host passes the path and does
not read the credential. The worker opens a private regular file without
following symlinks before confinement; it reads and closes that descriptor on
its first request. Its manifest still grants no access to the user's config
directory. The key never crosses the worker protocol or an argument list.

Brave Autosuggest needs an API token, and sharing the session environment
would expose unrelated credentials. A fixed, worker-specific file also works
under socket activation. A missing or rejected credential never prevents
opening the browser results page.

The live Brave worker test checks authenticated requests through its single-host
proxy. Revisit the file mechanism if Manifold gains a credential broker that can
supply just the credential needed for this endpoint.
