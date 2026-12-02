// SPDX-License-Identifier: Apache-2.0
// The Boom Box website: picks the install tab for this computer, and copies commands.

const tabs = [...document.querySelectorAll('[role="tab"]')];
const status = document.querySelector(".status");

function select(tab, focus = false) {
  for (const t of tabs) {
    const on = t === tab;
    t.setAttribute("aria-selected", String(on));
    t.tabIndex = on ? 0 : -1;
    document.getElementById(t.getAttribute("aria-controls")).hidden = !on;
  }
  if (focus) tab.focus();
}

for (const [i, tab] of tabs.entries()) {
  tab.addEventListener("click", () => select(tab));
  // Arrow keys move along the tabs (the usual tablist pattern).
  tab.addEventListener("keydown", (e) => {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
    if (step) select(tabs[(i + step + tabs.length) % tabs.length], true);
    if (e.key === "Home") select(tabs[0], true);
    if (e.key === "End") select(tabs[tabs.length - 1], true);
  });
}

// Start on this computer's tab.
const ua = navigator.userAgent;
const platform = navigator.userAgentData?.platform ?? navigator.platform ?? "";
const os = /Windows|Win32|Win64/i.test(platform + ua) ? "windows" : /Mac|iPhone|iPad/i.test(platform + ua) ? "mac" : "linux";
select(document.getElementById(`tab-${os}`));
if (/Android|iPhone|iPad|Mobile/i.test(ua)) document.querySelector(".phone-note").hidden = false;

async function copy(text) {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    // Older browsers, or no clipboard permission: copy from a selected text box.
    const box = document.createElement("textarea");
    box.value = text;
    box.setAttribute("readonly", "");
    box.style.position = "fixed";
    box.style.opacity = "0";
    document.body.append(box);
    box.select();
    const ok = document.execCommand("copy");
    box.remove();
    return ok;
  }
}

for (const button of document.querySelectorAll("[data-copy]")) {
  button.addEventListener("click", async () => {
    const text = document.getElementById(button.dataset.copy).textContent.trim();
    const ok = await copy(text);
    button.textContent = ok ? "Copied" : "Select it";
    status.textContent = ok ? "Copied. Paste it in your terminal." : "Couldn't copy: select the command and copy it yourself.";
    setTimeout(() => {
      button.textContent = "Copy";
    }, 1800);
  });
}
