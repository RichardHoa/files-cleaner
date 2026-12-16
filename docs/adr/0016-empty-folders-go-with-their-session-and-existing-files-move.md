---
status: accepted
---

# Empty Folders go with the Session that empties them, and Existing Folders' files can move

Two earlier rules made cleaning up a folder tedious. A folder a Session emptied was offered afterwards, unticked, as its own Session. An Existing Folder's files could only be marked Trash, never moved. Now a folder that a Session empties is trashed at the end of that same Session, as part of it, because approving the moves out of a folder is taken as approving that its empty shell goes. Folders that were already empty at scan time are still shown first, as a ticked Empty Folders part of the Plan, so the tool never acts on something the user hasn't seen. An Existing Folder's files can be moved into any folder, and an Existing Folder can be merged into another one, so the user can reorganise what is already there and not only what lies loose in the Scan Root.

## Considered Options

- **Keep Emptied Folders as a separate, unticked step:** rejected, because it was a second approval for something the user had already decided, and the empty folders it left behind were the clutter the tool exists to remove.
- **Trash already-empty folders straight after the scan:** rejected, because it would be the only change the tool ever makes without showing a Plan first.
- **Keep Existing Folders mark-Trash-only:** rejected, because merging and tidying existing folders by hand in Finder was the main thing users still had to do themselves.

## Consequences

- A folder holding a hidden file is never an Empty Folder: hidden files are never scanned, so the tool can't know they are safe to lose.
- A partial Undo brings back a trashed Empty Folder before putting any of its files back into it.
- A single file moved out of an Existing Folder lands directly in the target folder, so its old subfolders empty and go too. Merging the whole folder instead keeps its subfolder layout.
- Every Move, whatever its source, is approved in one Folders part of the Plan.
