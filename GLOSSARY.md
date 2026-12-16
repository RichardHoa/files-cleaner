# Files Cleaner

A desktop tool that tidies a messy folder (such as Downloads) by removing duplicates and then suggesting folders for what's left, always showing a plan first and keeping every change undoable.

## Language

These are the exact terms for talking about the tool. The app's screens may say the same things in plainer words (for example "Folders to leave alone" for Never-Touch Paths).

### Scanning

**Scan Root**:
The folder the user picks to clean; everything under it (recursively) is in scope, except Protected Paths, hidden files and symlinks, which are never scanned. Files without an extension are checked for duplicates but never sorted into Suggested Folders. What was left out (files without an extension, items that couldn't be read) is told to the user.
_Avoid_: target dir, source folder

**Loose File**:
A file with an extension sitting directly in the Scan Root, not inside any of its subfolders. Only Loose Files are gathered into Suggested Folders; files deeper down are still checked for duplicates, and a few are read to describe their subfolder as a place files could go.
_Avoid_: top-level file, root file

**Scan**:
All the work on one Scan Root, from the scan until nothing in its Plan is left to approve: scanning, reading files, and every Session run from it, one Session at a time. Scanning the same Scan Root again replaces its Scan, and quitting the app ends every Scan not running a Session. Several Scans may be open at once, but never two whose Scan Roots are the same or one inside the other. While a Scan is scanning or running a Session, nothing may be put back into its Scan Root.
_Avoid_: session, job, run

**Recent Scan Root**:
One of the last three folders the user started a scan of (most recent first, no repeats), offered so they can scan it again without picking. Picking a folder and then cancelling at the protected-path warning doesn't make it recent.
_Avoid_: recent folder, favourite, bookmark

**Protected Path**:
A path the tool leaves alone: built-in (System Folders, Disk Roots, OS Metadata Files, app libraries, developer folders such as `.git`, `node_modules` or a `target` next to `Cargo.toml`) or listed by the user as Never-Touch. The user may still pick one, or a folder inside one, as the Scan Root after a warning; only the Protected Paths inside that Scan Root are then left alone.
_Avoid_: excluded path, ignored folder

**System Folder**:
A Protected Path that belongs to the operating system or to installed apps' settings (e.g. `/System` and `~/Library` on macOS, `C:\Windows` and `AppData` on Windows, `/usr` and `~/.config` on Linux); everything inside it is protected too. Each OS has its own list.
_Avoid_: OS folder, Library folder

**Disk Root**:
The top folder of a disk (`/`, a drive such as `C:\`, a mounted volume). Only the root itself is protected, not the folders on the disk.
_Avoid_: volume, drive

**OS Metadata File**:
A file an operating system's file manager keeps inside ordinary folders (`.DS_Store`, `Thumbs.db`, `desktop.ini`, `.directory`). Every OS's metadata files are protected on every OS, since disks move between machines.
_Avoid_: Finder metadata, junk file

**Never-Touch Path**:
A Protected Path the user added themselves.
_Avoid_: pinned folder, whitelist

**Package**:
A folder whose contents only make sense together, such as an app bundle (`.app`) or a document saved as a folder (`.pages`, `.sparsebundle`); treated as one indivisible item on every OS, wherever the folder came from.
_Avoid_: bundle

### Duplicates

**Duplicate Group**:
A set of two or more files with byte-identical contents, regardless of name or location.
_Avoid_: dupes, clones

**Kept Copy**:
A copy in a Duplicate Group that stays. Every copy is either kept or trashed, and any number of copies may be kept, none included.
_Avoid_: Keeper, original, master copy

**Filed Copy**:
The one Kept Copy of a Duplicate Group that is sorted into Suggested Folders like any other file; the group's other Kept Copies stay where they are.
_Avoid_: Keeper, primary copy

**Default Copy Rule**:
The setting that picks which copy of a Duplicate Group starts out kept: the newest, the oldest, or the one with the shortest path. Every other copy starts out trashed.
_Avoid_: keeper rule, preference

### Planning

**Plan**:
The full list of proposed Operations for one Scan Root, shown grouped by Reason, one line per Operation, with the selected Operation's Reason beside it, for the user to approve or untick. The Plan is approved one part at a time, in any order: the Duplicate Groups' copies marked Trash, every Move into a folder, Suggested or Existing (with the files in Suggested Folders marked Trash), the Unsorted files and Existing Folders' files marked Trash, or the Empty Folders ticked; each approval is its own Session. Nothing happens to the files before a part is approved.
_Avoid_: preview, proposal

**Operation**:
One atomic file-system change: Move (possibly under a new name), Trash, or Create Folder. A rename is never an Operation of its own. The tool never edits file contents and never deletes permanently.
_Avoid_: action, step, task

**Reason**:
Why the Plan proposes an Operation: a **Duplicate** (naming the group's Filed Copy, if any copy is kept), a **Suggested Folder** (naming that folder) or an **Empty Folder** (one already empty is offered for Trash, ticked; one a Session empties is trashed at the end of that Session, as part of it). The Plan is grouped by Reason. Why an Operation was skipped or failed is not a Reason: that is its Note.
_Avoid_: cause, source, explanation

**Note**:
Why an Operation of a Session didn't happen: why it was skipped, failed or couldn't be recovered, or why the last Undo or Redo of it didn't happen ("It no longer exists").
_Avoid_: reason

**Trash** (Operation):
Taking a file out of the user's way without destroying it, sending it to the System Trash.
_Avoid_: delete, remove

**System Trash**:
The OS's own trash can, where every Trash sends files; shown as "Trash" on macOS and Linux and "Recycle Bin" on Windows. The user empties it through the OS; the tool never does.
_Avoid_: Holding Folder, Trash Destination, quarantine

**Clash Suffix**:
The ` (1)`, ` (2)`, … added before the extension when a file's new name is already taken (`notes (1).pptx`); the same style on every OS. Names that differ only in letter case count as taken.
_Avoid_: Finder-style suffix, copy suffix

### Grouping

**Kind**:
The broad sort of file a Loose File is, told from its extension alone: Documents, Spreadsheets, Presentations, Images, Videos, Audio, Installers, Archives, Books, Fonts, Code, Calendar and contacts, or Other. The tool may propose a Suggested Folder for files of one Kind. The screens may call it "file type".
_Avoid_: file type, category, format

**Suggested Folder**:
A folder the Plan gathers Loose Files into: made by one of the user's Rules, proposed by the tool, or added by the user. A Rule's folder holds the files it matched, however few, which are never read unless the Rule groups by meaning; when the Rule puts its files into one named folder, the tool may place other read files in it too. For the rest, the tool proposes one only for files that share a topic (at least half of them, and at least two) or for files of one kind it never reads, such as images (or of any kind, without the Grouping Models), and names it after that topic or kind; read files that share no topic are left where they are. It goes into the existing folder it matched or the user picked, a new folder in the Scan Root (the default) or somewhere else the user picks on the same disk. Trashing all its files is done by marking them Trash, never as where it goes. The user can merge several folders, Suggested or Existing, into one of them or into a new one, or not make it at all: all its files go to Unsorted, keeping their marks Trash, and it goes away; it also goes away once nothing is left in it. Moving files, one or many, takes only the ones not marked Trash; a mark Trash belongs to the file, wherever it's listed. A Suggested Folder always has a name: leaving the name empty never means "trash".
_Avoid_: cluster, group, category, proposed folder

**Existing Folder**:
A folder directly in the Scan Root that the Plan doesn't create; it stays one when files are moved into it. Protected Paths and Packages are never Existing Folders. Its files, at any depth, can be marked Trash, one by one or all at once, and are trashed with Unsorted's, except a Duplicate Group's copy, which is trashed with the Duplicate Groups. They can also be moved into any other folder, landing directly in it; merging it into another folder instead moves everything in it, keeping its subfolders. Once its files are gone, the folder itself is trashed as an Empty Folder if nothing is left in it.
_Avoid_: old folder, subfolder, current folder

**Empty Folder**:
A folder in the Scan Root holding nothing but OS Metadata Files and other Empty Folders; only the topmost of nested Empty Folders is trashed. A folder holding a hidden file is not empty. The Scan Root, Protected Paths, Packages and the folders inside them are never Empty Folders.
_Avoid_: Emptied Folder, blank folder

**Unsorted**:
The Loose Files no Suggested Folder takes. Unsorted is not a folder: nothing is made for it, and its files stay exactly where they are. A file here can be marked Trash like any other.
_Avoid_: left files, leftovers, remaining files

**Rule**:
A saved instruction for how Loose Files are sorted into Suggested Folders at every scan, built by the user on the Rules screen from what files it matches and where they go. Some Rules group by fields (date, kind, name); others group by meaning ("by project"). A Rule only shapes the Plan: its Operations are reviewed and approved like any other. Rules may overlap: a file that two Rules match goes where the first one in the list says, and the Rules screen marks the later one.
_Avoid_: automation, filter, preset, instruction

**Grouping Models**:
The two models the app downloads once, with the user's consent, to read inside files and suggest folders from what they're about. They are the only thing the app ever downloads. Without them, Suggested Folders come from file kind, name and date only. The user may swap the model that describes each file for one they pick; the model that compares the descriptions is always the app's own.
_Avoid_: AI, smart features, LLM

### History

**Session**:
One approved Plan, or part of one, being carried out, from the first Operation to the last; the unit that Undo reverses. A Session from the Review screen is one approved part of the Plan. Every Operation that can happen does: one that can't is skipped with a Note and the rest carry on. Any approved Plan that changes something on disk is a Session, even if some of its Operations were skipped; one where nothing happened is not. Trying a skipped or failed Operation again later adds it to the same Session.
_Avoid_: run, job, cleanup

**Journal**:
The record of a Session's Operations, each written down before it happens with its Reason, so the Session can be undone even after the app restarts and History can say why each file moved or went to Trash.
_Avoid_: log, history file

**Undo**:
Reversing completed Operations of a Session, in reverse order, using its Journal: all of them at once, or only the ones the user picks. An Empty Folder the Session trashed comes back first when any file that was in it is undone. A file the user has emptied from the System Trash can't be recovered.
_Avoid_: rollback, revert, put back

**Stop** (a Session):
Stopping a Session while it is still being carried out and undoing everything it did so far, once the Operation under way has finished. If everything goes back, no Session is kept; if some files can't, the Session stays, partly undone, with a Note on each. Stopping has no partial form: there is no stopping that keeps what was done.
_Avoid_: cancel, abort, put back

**Redo**:
Carrying out an undone Operation again, putting the item back where its Session put it (or in the System Trash again, for a Trash); skipped if the item changed since Undo put it back.
_Avoid_: reapply, replay
