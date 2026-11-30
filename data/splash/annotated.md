# Cache Migration — Plan

*Drafted by the agent. Reviewed in place, in this file.*{>>Second pass done. Three edits left to accept.<<}

## Summary

We move the session cache off the local disk and onto the shared store. The
cutover is {==a single deploy with no downtime==}{>>The cold cache is the risk,
not downtime.<<} and the old files are removed a week later.

## Steps

1. Ship the dual-write path behind a {~~flag~>feature flag~~}.
2. Backfill the existing keys {--overnight--}{>>Run it in daylight, with eyes on it.<<}.
3. {++Warm the shared store from the backfill.++}
4. Flip reads to the shared store.
5. {==Delete the local cache directory==}{>>Not in this release — wait out the
   rollback window.<<}

## Risk

The shared store adds a network hop to every read. Measured against the local
disk it costs {==under a millisecond==}{>>p50 on an idle box. Give me p99.<<}, which is well inside our budget.

> Rollback is a flag flip. Nothing to undo.

{>>Only true until step 5 runs.<<}

## Open questions

- [ ] Who owns the backfill job after this ships?
- [x] Do we need per-tenant isolation? — no, the key prefix is enough
