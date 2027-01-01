// Lazy Pagefind search controller for the ZeroDeck static website.
// Loaded only on first open of #zd-search-dialog; no framework and no eager fetch.
const PAGEFIND_CONFIG = {
  bundlePath: "/zerodeck/pagefind/",
  baseUrl: "/zerodeck/",
  script: "/zerodeck/pagefind/pagefind.js",
};
const SEARCH_DEBOUNCE_MS = 100;
const MAX_RESULTS = 12;

function initSearch(dialog) {
  const trigger = document.querySelector("[data-zd-search-open]");
  const form = dialog.querySelector("[data-zd-search-form]");
  const input = dialog.querySelector("[data-zd-search-input]");
  const status = dialog.querySelector("[data-zd-search-status]");
  const list = dialog.querySelector("[data-zd-search-results]");
  const closeButton = dialog.querySelector("[data-zd-search-close]");
  if (!form || !input || !status || !list) return;

  let pagefindPromise = null;
  let debounceTimer = 0;
  let requestId = 0;
  let results = [];
  let activeIndex = -1;

  function setStatus(text, state) {
    status.textContent = text;
    if (state) dialog.setAttribute("data-zd-search-state", state);
  }

  function ensurePagefind() {
    if (!pagefindPromise) {
      pagefindPromise = import(PAGEFIND_CONFIG.script).then(async (pagefind) => {
        await pagefind.options({
          basePath: PAGEFIND_CONFIG.bundlePath,
          baseUrl: PAGEFIND_CONFIG.baseUrl,
        });
        return pagefind;
      });
    }
    return pagefindPromise;
  }

  function clearResults() {
    results = [];
    activeIndex = -1;
    list.replaceChildren();
    input.setAttribute("aria-expanded", "false");
    input.removeAttribute("aria-activedescendant");
  }

  function appendExcerpt(target, html) {
    const template = document.createElement("template");
    template.innerHTML = html || "";
    const copy = (node, out) => {
      node.childNodes.forEach((child) => {
        if (child.nodeType === Node.TEXT_NODE) {
          out.append(child.textContent);
        } else if (child.nodeType === Node.ELEMENT_NODE) {
          if (child.tagName === "MARK") {
            const mark = document.createElement("mark");
            mark.textContent = child.textContent;
            out.append(mark);
          } else {
            copy(child, out);
          }
        }
      });
    };
    copy(template.content, target);
  }

  function setActive(index) {
    if (!results.length) {
      activeIndex = -1;
      input.removeAttribute("aria-activedescendant");
      return;
    }
    activeIndex = (index + results.length) % results.length;
    for (let i = 0; i < list.children.length; i += 1) {
      const item = list.children[i];
      const active = i === activeIndex;
      item.classList.toggle("zd-search-result--active", active);
      item.setAttribute("aria-selected", active ? "true" : "false");
    }
    const current = list.children[activeIndex];
    if (current) {
      input.setAttribute("aria-activedescendant", current.id);
      current.scrollIntoView({ block: "nearest" });
    }
  }

  function renderResults(items, query) {
    results = items;
    const fragment = document.createDocumentFragment();
    items.forEach((item, index) => {
      const row = document.createElement("li");
      row.className = "zd-search-result";
      row.id = `zd-search-result-${index}`;
      row.setAttribute("role", "option");
      row.setAttribute("aria-selected", "false");
      row.setAttribute("data-zd-search-result", "");

      const link = document.createElement("a");
      link.className = "zd-search-result-link";
      link.href = item.url;
      link.setAttribute("data-zd-search-result-link", "");

      const title = document.createElement("span");
      title.className = "zd-search-result-title";
      title.textContent = item.title;

      const excerpt = document.createElement("span");
      excerpt.className = "zd-search-result-excerpt";
      appendExcerpt(excerpt, item.excerpt);

      const url = document.createElement("span");
      url.className = "zd-search-result-url";
      url.textContent = item.url;

      link.append(title, excerpt, url);
      row.append(link);
      fragment.append(row);
    });
    list.replaceChildren(fragment);
    input.setAttribute("aria-expanded", items.length > 0 ? "true" : "false");
    setActive(items.length ? 0 : -1);
    const label = items.length === 1 ? "1 result" : `${items.length} results`;
    setStatus(`${label} for “${query}”. Use Up and Down arrows and Enter to open.`, "results");
  }

  async function runSearch(query) {
    const trimmed = query.trim();
    if (!trimmed) {
      clearResults();
      setStatus("Type to search the documentation.", "idle");
      return;
    }
    const token = (requestId += 1);
    clearResults();
    setStatus(`Searching for “${trimmed}”…`, "loading");
    try {
      const pagefind = await ensurePagefind();
      const search = await pagefind.search(trimmed);
      const data = await Promise.all(
        search.results.slice(0, MAX_RESULTS).map((result) => result.data()),
      );
      if (token !== requestId || !input.value.trim()) return;
      const items = data.map((entry) => ({
        url: entry.url || PAGEFIND_CONFIG.baseUrl,
        title: (entry.meta && entry.meta.title) || entry.url || "",
        excerpt: entry.excerpt || entry.content || "",
      }));
      if (!items.length) {
        clearResults();
        setStatus(`No results for “${trimmed}”.`, "empty");
        return;
      }
      renderResults(items, trimmed);
    } catch {
      if (token !== requestId) return;
      clearResults();
      setStatus("Search is unavailable right now. Try the documentation index instead.", "error");
    }
  }

  function scheduleSearch() {
    window.clearTimeout(debounceTimer);
    debounceTimer = window.setTimeout(() => {
      void runSearch(input.value);
    }, SEARCH_DEBOUNCE_MS);
  }

  function openResult() {
    if (activeIndex >= 0 && results[activeIndex]) {
      window.location.href = results[activeIndex].url;
      return true;
    }
    return false;
  }

  form.addEventListener("submit", (event) => {
    event.preventDefault();
    if (!openResult()) void runSearch(input.value);
  });
  input.addEventListener("input", scheduleSearch);
  input.addEventListener("keydown", (event) => {
    if (event.key === "ArrowDown") {
      event.preventDefault();
      setActive(activeIndex + 1);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      setActive(activeIndex - 1);
    } else if (event.key === "Enter" && results.length) {
      event.preventDefault();
      openResult();
    }
  });
  dialog.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      event.preventDefault();
      dialog.close();
      return;
    }
    if (event.key !== "Tab") return;
    const focusable = Array.from(
      dialog.querySelectorAll('a[href], button:not([disabled]), input:not([disabled]), [tabindex]:not([tabindex="-1"])'),
    ).filter((element) => element.getClientRects().length > 0);
    if (!focusable.length) return;
    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    if (event.shiftKey && (document.activeElement === first || !dialog.contains(document.activeElement))) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && (document.activeElement === last || !dialog.contains(document.activeElement))) {
      event.preventDefault();
      first.focus();
    }
  });
  dialog.addEventListener("cancel", (event) => {
    event.preventDefault();
    dialog.close();
  });
  dialog.addEventListener("click", (event) => {
    if (event.target === dialog) dialog.close();
  });
  dialog.addEventListener("close", () => {
    input.setAttribute("aria-expanded", "false");
    if (trigger) trigger.focus();
  });
  if (closeButton) {
    closeButton.addEventListener("click", () => {
      dialog.close();
    });
  }
  if (dialog.open) input.focus();
}

const searchDialog = document.querySelector("[data-zd-search-dialog]");
if (searchDialog) initSearch(searchDialog);
