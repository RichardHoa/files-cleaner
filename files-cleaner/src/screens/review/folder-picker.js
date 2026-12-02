// A sheet, not a menu: with many Suggested Folders a menu runs off the screen, and typing finds one
// faster.
import { el } from "../../shared/dom.js";
import { matchingFolders } from "./review-choices.js";

/** `extra` are picks that are no Suggested Folder, listed apart and never filtered out. */
export function folderPicker({ title, folders, label, pick, extra }) {
  const filter = el("input", { type: "search", className: "folder-picker-filter", placeholder: "Filter folders", ariaLabel: "Filter folders", spellcheck: false });
  const list = el("ul", { className: "folder-picker-list", role: "listbox", ariaLabel: "Folders" });
  const none = el("p", { className: "note" }, "No folders match");
  const cancel = el("button", { type: "button" }, "Cancel");
  const extras = extra.map(({ label: text, action }) => {
    const button = el("button", { type: "button" }, text);
    button.addEventListener("click", () => close(action));
    return button;
  });
  const sheet = el("dialog", { className: "sheet folder-picker", ariaLabel: title }, el("h2", {}, title), filter, list, none, el("div", { className: "actions" }, ...extras, cancel));
  let shown = folders;
  let active = 0;

  function close(then) {
    sheet.close();
    sheet.remove();
    then?.();
  }

  function draw() {
    shown = matchingFolders(folders, filter.value, label);
    active = Math.min(active, Math.max(shown.length - 1, 0));
    list.replaceChildren(
      ...shown.map((folder, i) => {
        const option = el("li", { className: "folder-picker-option", role: "option", ariaSelected: String(i === active) }, label(folder));
        option.addEventListener("click", () => close(() => pick(folder)));
        return option;
      }),
    );
    list.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
    none.hidden = shown.length > 0;
  }

  filter.addEventListener("input", () => {
    active = 0;
    draw();
  });
  // The focus stays in the field, so the arrows move through the list as the user types.
  filter.addEventListener("keydown", (event) => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      active = Math.min(Math.max(active + (event.key === "ArrowDown" ? 1 : -1), 0), Math.max(shown.length - 1, 0));
      draw();
    } else if (event.key === "Enter" && shown[active]) {
      event.preventDefault();
      close(() => pick(shown[active]));
    }
  });
  cancel.addEventListener("click", () => close());
  sheet.addEventListener("cancel", (event) => {
    event.preventDefault();
    close();
  });

  draw();
  document.body.append(sheet);
  sheet.showModal();
  filter.focus();
}
