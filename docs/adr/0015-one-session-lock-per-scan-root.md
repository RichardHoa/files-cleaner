---
status: accepted
---

# One Sessions lock per Scan Root, and reading one Scan at a time

Several Scans may now be open at once, so the user can keep working on Desktop while Downloads is still moving files. The single lock that let only one Session run anywhere is replaced by one lock per Scan Root. Two Scans whose Scan Roots are the same, or one inside the other, are never open together, so their Sessions can never touch the same files. Inside one Scan, Sessions still run one at a time.

Reading files stays one Scan at a time; the others wait their turn, as two readings would load the Grouping Models twice and each would take longer than waiting.

## Considered Options

- **Keep one global lock and queue every Session:** rejected, since a long Move in Downloads would block a quick duplicate trash on Desktop for no safety gain.
- **Read several Scans in parallel:** rejected for the memory and speed cost above.

## Consequences

- Undo, Redo and Retry into a Scan Root that is scanning or running a Session are refused until it finishes, since the Plan being carried out there doesn't know about the file.
