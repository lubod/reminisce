// Progressive-enhancement navigation layout + code copy buttons.
(() => {
  const header = document.querySelector(".site-header");
  const inner = header?.querySelector(".header-inner");
  const menu = document.getElementById("site-menu");

  if (header && inner && menu) {
    // Load popover polyfill only when native support is missing.
    if (!Object.hasOwn(HTMLElement.prototype, "popover")) {
      import("https://unpkg.com/@oddbird/popover-polyfill@latest/dist/popover.min.js").catch(() => {});
    }

    let lastHeaderWidth = 0;

    const updateNavLayout = (force = false) => {
      const currentWidth = header.clientWidth;
      const isCurrentlyWide = header.classList.contains("is-wide");

      // Avoid thrashing while collapsed unless the header grew.
      if (!force && !isCurrentlyWide && currentWidth <= lastHeaderWidth) {
        return;
      }
      lastHeaderWidth = currentWidth;

      const wasOpen =
        !isCurrentlyWide &&
        menu.hasAttribute("popover") &&
        typeof menu.matches === "function" &&
        menu.matches(":popover-open");

      header.classList.add("is-measuring", "is-wide");
      menu.removeAttribute("popover");

      const fits = inner.scrollWidth <= inner.clientWidth;

      if (!fits) {
        header.classList.remove("is-wide");
        menu.setAttribute("popover", "auto");
        if (wasOpen && typeof menu.showPopover === "function") {
          try {
            menu.showPopover();
          } catch (_) {
            // Ignore if already open or unsupported.
          }
        }
      }

      requestAnimationFrame(() => header.classList.remove("is-measuring"));
    };

    if ("ResizeObserver" in window) {
      const ro = new ResizeObserver(() => updateNavLayout(false));
      ro.observe(header);
      ro.observe(menu);
    } else {
      window.addEventListener("resize", () => updateNavLayout(true));
    }

    menu.addEventListener("click", (event) => {
      const link = event.target.closest("a");
      if (link && !header.classList.contains("is-wide") && typeof menu.hidePopover === "function") {
        try {
          menu.hidePopover();
        } catch (_) {
          // Ignore if already closed.
        }
      }
    });

    updateNavLayout(true);
  }

  // Copy buttons for code figures
  const statusEl = document.getElementById("copy-status");
  document.querySelectorAll("[data-copy-target]").forEach((button) => {
    button.addEventListener("click", async () => {
      const targetId = button.getAttribute("data-copy-target");
      const codeEl = targetId ? document.getElementById(targetId) : null;
      if (!codeEl) return;

      const originalLabel = button.textContent;
      try {
        await navigator.clipboard.writeText(codeEl.textContent || "");
        button.textContent = "Copied!";
        if (statusEl) statusEl.textContent = "Commands copied to clipboard.";
      } catch (_) {
        button.textContent = "Copy failed";
        if (statusEl) statusEl.textContent = "Unable to copy automatically. Select the text manually.";
      }
      window.setTimeout(() => {
        button.textContent = originalLabel;
      }, 2000);
    });
  });
})();
