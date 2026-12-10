(() => {
  const GROUPS = [
    { key: "new_bot_sessions", title: "✨ 新建 Bot 会话", badge: "✨" },
    { key: "bot_sessions", title: "🤖 Bot 会话", badge: "🤖" },
    { key: "bot_items", title: "📌 已有 Item（支持挂原图附件）", badge: "📌" },
    { key: "worktree_agents", title: "🛠️ Worktree 活跃 Agent", badge: "🛠️" },
  ];

  const state = {
    source: "",
    texts: [],
    allImages: [],
    keptImages: new Set(),
    textExpanded: false,
    sessionsLoaded: false,
    report: {
      new_bot_sessions: [],
      bot_sessions: [],
      bot_items: [],
      worktree_agents: [],
      warnings: [],
    },
    lastTargetId: null,
    selectedId: null,
    dropdownOpen: false,
    query: "",
    highlightedIdx: 0,
    sending: false,
    isComposing: false,
  };

  const el = {
    targetTrigger: document.getElementById("targetTrigger"),
    targetBadge: document.getElementById("targetBadge"),
    targetLabel: document.getElementById("targetLabel"),
    refreshBtn: document.getElementById("refreshBtn"),
    itemAttachBanner: document.getElementById("itemAttachBanner"),
    discoveryWarn: document.getElementById("discoveryWarn"),
    dropdown: document.getElementById("dropdown"),
    searchInput: document.getElementById("searchInput"),
    sessionList: document.getElementById("sessionList"),
    textCard: document.getElementById("textCard"),
    textMeta: document.getElementById("textMeta"),
    toggleTextBtn: document.getElementById("toggleTextBtn"),
    textPreview: document.getElementById("textPreview"),
    imageCard: document.getElementById("imageCard"),
    imageMeta: document.getElementById("imageMeta"),
    restoreImagesBtn: document.getElementById("restoreImagesBtn"),
    thumbStrip: document.getElementById("thumbStrip"),
    emptyPayload: document.getElementById("emptyPayload"),
    errorBanner: document.getElementById("errorBanner"),
    noteInput: document.getElementById("noteInput"),
    cancelBtn: document.getElementById("cancelBtn"),
    sendBtn: document.getElementById("sendBtn"),
  };

  function postIpc(msg) {
    if (window.ipc && typeof window.ipc.postMessage === "function") {
      window.ipc.postMessage(JSON.stringify(msg));
    }
  }

  function allEntries() {
    const out = [];
    for (const g of GROUPS) {
      const list = state.report[g.key] || [];
      for (const item of list) {
        out.push({ ...item, _badge: g.badge, _groupKey: g.key });
      }
    }
    return out;
  }

  function findSelected() {
    if (!state.selectedId) return null;
    return allEntries().find((e) => e.id === state.selectedId) || null;
  }

  function filteredGroupedEntries() {
    const q = state.query.trim().toLowerCase();
    const groups = [];
    const flat = [];
    for (const g of GROUPS) {
      const list = (state.report[g.key] || []).filter((item) => {
        if (!q) return true;
        const hay = [item.label, item.detail || "", item.state || "", item.id]
          .join(" ")
          .toLowerCase();
        return hay.includes(q);
      });
      if (list.length > 0) {
        groups.push({ ...g, items: list });
        for (const item of list) {
          flat.push(item);
        }
      }
    }
    return { groups, flat };
  }

  function renderSelectedHeader() {
    const selected = findSelected();
    if (!state.sessionsLoaded && !selected) {
      el.targetBadge.textContent = "⏳";
      el.targetLabel.textContent = "正在发现 Orca 会话…";
    } else if (selected) {
      el.targetBadge.textContent = selected._badge;
      el.targetLabel.textContent = selected.label;
    } else {
      el.targetBadge.textContent = "⚠️";
      el.targetLabel.textContent = "未发现可用 Orca 会话";
    }

    if (selected && selected.group === "bot_item") {
      const keptCount = state.keptImages.size;
      el.itemAttachBanner.textContent =
        keptCount > 0
          ? `📌 将随消息附带 ${keptCount} 张原图附件（--file）`
          : "📌 投递到已有 Item（当前无保留截图，将仅发送文本）";
      el.itemAttachBanner.classList.remove("hidden");
    } else {
      el.itemAttachBanner.classList.add("hidden");
    }

    const warns = state.report.warnings || [];
    if (warns.length > 0) {
      el.discoveryWarn.textContent = `提示：${warns[0]}${
        warns.length > 1 ? `（另有 ${warns.length - 1} 条）` : ""
      }`;
      el.discoveryWarn.classList.remove("hidden");
    } else {
      el.discoveryWarn.classList.add("hidden");
    }

    updateSendEnabled();
  }

  function renderDropdownList() {
    el.sessionList.innerHTML = "";
    if (!state.sessionsLoaded) {
      const loading = document.createElement("div");
      loading.className = "session-empty";
      loading.textContent = "正在拉取 Bot、已有 Item 与 Worktree Agent…";
      el.sessionList.appendChild(loading);
      return;
    }

    const { groups, flat } = filteredGroupedEntries();
    if (flat.length === 0) {
      const empty = document.createElement("div");
      empty.className = "session-empty";
      empty.textContent = state.query.trim()
        ? "没有匹配的 Orca 会话或 Item"
        : "未发现活跃的 Orca 会话，请确认本机 Orca 正在运行";
      el.sessionList.appendChild(empty);
      return;
    }

    if (state.highlightedIdx >= flat.length) {
      state.highlightedIdx = 0;
    }

    let flatCursor = 0;
    for (const g of groups) {
      const heading = document.createElement("div");
      heading.className = "group-title";
      heading.textContent = g.title;
      el.sessionList.appendChild(heading);

      for (const item of g.items) {
        const idx = flatCursor++;
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "session-item";
        if (item.id === state.selectedId) btn.classList.add("selected");
        if (idx === state.highlightedIdx) btn.classList.add("highlighted");

        const top = document.createElement("div");
        top.className = "session-item-top";

        const lbl = document.createElement("span");
        lbl.className = "session-item-label";
        lbl.textContent = item.label;
        top.appendChild(lbl);

        if (item.state) {
          const pill = document.createElement("span");
          pill.className = "state-pill";
          pill.textContent = item.state;
          top.appendChild(pill);
        }
        btn.appendChild(top);

        if (item.detail) {
          const det = document.createElement("div");
          det.className = "session-item-detail";
          det.textContent = item.detail;
          btn.appendChild(det);
        }

        btn.addEventListener("mouseenter", () => {
          state.highlightedIdx = idx;
          syncHighlightClass();
        });
        btn.addEventListener("click", () => {
          selectTarget(item.id);
        });
        el.sessionList.appendChild(btn);
      }
    }
  }

  function syncHighlightClass() {
    const items = el.sessionList.querySelectorAll(".session-item");
    items.forEach((node, idx) => {
      node.classList.toggle("highlighted", idx === state.highlightedIdx);
      if (idx === state.highlightedIdx) {
        node.scrollIntoView({ block: "nearest" });
      }
    });
  }

  function openDropdown() {
    state.dropdownOpen = true;
    state.query = "";
    el.searchInput.value = "";
    state.highlightedIdx = 0;
    el.dropdown.classList.remove("hidden");
    el.targetTrigger.setAttribute("aria-expanded", "true");
    renderDropdownList();
    setTimeout(() => el.searchInput.focus(), 0);
  }

  function closeDropdown(refocusNote) {
    state.dropdownOpen = false;
    el.dropdown.classList.add("hidden");
    el.targetTrigger.setAttribute("aria-expanded", "false");
    if (refocusNote) {
      el.noteInput.focus();
    }
  }

  function selectTarget(id) {
    state.selectedId = id;
    renderSelectedHeader();
    closeDropdown(true);
  }

  function renderPayloadPreview() {
    const combinedText = state.texts.join("\n\n---\n\n");
    if (combinedText.length > 0) {
      el.textCard.classList.remove("hidden");
      el.textMeta.textContent = `微信文本 · ${combinedText.length} 字${
        state.source ? `（${state.source}）` : ""
      }`;
      el.textPreview.textContent = combinedText;
      el.textPreview.classList.toggle("collapsed", !state.textExpanded);

      const needsToggle =
        combinedText.length > 110 || combinedText.split("\n").length > 3;
      el.toggleTextBtn.classList.toggle("hidden", !needsToggle);
      el.toggleTextBtn.textContent = state.textExpanded ? "收起" : "展开全文";
    } else {
      el.textCard.classList.add("hidden");
    }

    const totalImgs = state.allImages.length;
    const keptImgs = state.allImages.filter((img) =>
      state.keptImages.has(img.saved_name)
    );

    if (totalImgs > 0) {
      el.imageCard.classList.remove("hidden");
      el.imageMeta.textContent = `截图附件（${keptImgs.length}/${totalImgs}）`;
      el.restoreImagesBtn.classList.toggle("hidden", keptImgs.length === totalImgs);

      el.thumbStrip.innerHTML = "";
      for (const img of keptImgs) {
        const box = document.createElement("div");
        box.className = "thumb-item";
        box.title = `${img.saved_name}（源: ${img.original_name}）`;

        const pic = document.createElement("img");
        pic.src = `/image/${encodeURIComponent(img.saved_name)}`;
        pic.alt = img.saved_name;
        box.appendChild(pic);

        const removeBtn = document.createElement("button");
        removeBtn.type = "button";
        removeBtn.className = "thumb-remove";
        removeBtn.title = "剔除此截图";
        removeBtn.textContent = "×";
        removeBtn.addEventListener("click", () => {
          state.keptImages.delete(img.saved_name);
          renderPayloadPreview();
          renderSelectedHeader();
        });
        box.appendChild(removeBtn);

        el.thumbStrip.appendChild(box);
      }
    } else {
      el.imageCard.classList.add("hidden");
    }

    const hasAnything = combinedText.length > 0 || keptImgs.length > 0;
    el.emptyPayload.classList.toggle("hidden", hasAnything);
    updateSendEnabled();
  }

  function updateSendEnabled() {
    const selected = findSelected();
    const hasContent =
      state.texts.length > 0 ||
      state.keptImages.size > 0 ||
      el.noteInput.value.trim().length > 0;
    el.sendBtn.disabled = state.sending || !selected || !hasContent;
    el.sendBtn.textContent = state.sending ? "正在投递…" : "发送到 Orca";
  }

  function showError(msg) {
    if (!msg) {
      el.errorBanner.classList.add("hidden");
      el.errorBanner.textContent = "";
    } else {
      el.errorBanner.textContent = msg;
      el.errorBanner.classList.remove("hidden");
    }
  }

  function submitDelivery() {
    if (state.sending) return;
    const selected = findSelected();
    if (!selected) {
      showError("请先选择一个目标 Orca 会话。");
      return;
    }
    const note = el.noteInput.value;
    const kept = state.allImages
      .filter((img) => state.keptImages.has(img.saved_name))
      .map((img) => img.saved_name);
    if (state.texts.length === 0 && kept.length === 0 && note.trim().length === 0) {
      showError("文本、截图和附言不能全部为空。");
      return;
    }

    state.sending = true;
    showError("");
    updateSendEnabled();
    postIpc({
      type: "submit",
      target_id: selected.id,
      user_note: note,
      kept_images: kept,
    });
  }

  // Event wiring
  el.targetTrigger.addEventListener("click", () => {
    if (state.dropdownOpen) {
      closeDropdown(true);
    } else {
      openDropdown();
    }
  });

  el.refreshBtn.addEventListener("click", () => {
    state.sessionsLoaded = false;
    el.refreshBtn.classList.add("spinning");
    renderSelectedHeader();
    if (state.dropdownOpen) renderDropdownList();
    postIpc({ type: "refresh_sessions" });
  });

  el.searchInput.addEventListener("input", (e) => {
    state.query = e.target.value;
    state.highlightedIdx = 0;
    renderDropdownList();
  });

  el.searchInput.addEventListener("keydown", (e) => {
    if (state.isComposing || e.isComposing || e.keyCode === 229) return;
    const { flat } = filteredGroupedEntries();
    if (e.key === "ArrowDown") {
      e.preventDefault();
      if (flat.length > 0) {
        state.highlightedIdx = (state.highlightedIdx + 1) % flat.length;
        syncHighlightClass();
      }
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      if (flat.length > 0) {
        state.highlightedIdx =
          (state.highlightedIdx - 1 + flat.length) % flat.length;
        syncHighlightClass();
      }
    } else if (e.key === "Enter") {
      e.preventDefault();
      if (flat[state.highlightedIdx]) {
        selectTarget(flat[state.highlightedIdx].id);
      }
    } else if (e.key === "Escape") {
      e.preventDefault();
      closeDropdown(true);
    }
  });

  el.toggleTextBtn.addEventListener("click", () => {
    state.textExpanded = !state.textExpanded;
    renderPayloadPreview();
  });

  el.restoreImagesBtn.addEventListener("click", () => {
    for (const img of state.allImages) {
      state.keptImages.add(img.saved_name);
    }
    renderPayloadPreview();
    renderSelectedHeader();
  });

  el.noteInput.addEventListener("compositionstart", () => {
    state.isComposing = true;
  });
  el.noteInput.addEventListener("compositionend", () => {
    state.isComposing = false;
  });
  el.noteInput.addEventListener("input", () => {
    showError("");
    updateSendEnabled();
  });

  el.cancelBtn.addEventListener("click", () => {
    postIpc({ type: "cancel" });
  });
  el.sendBtn.addEventListener("click", () => {
    submitDelivery();
  });

  document.addEventListener("click", (e) => {
    if (
      state.dropdownOpen &&
      !el.dropdown.contains(e.target) &&
      !el.targetTrigger.contains(e.target)
    ) {
      closeDropdown(false);
    }
  });

  document.addEventListener("keydown", (e) => {
    if (state.isComposing || e.isComposing || e.keyCode === 229) return;
    if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
      e.preventDefault();
      submitDelivery();
    } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
      e.preventDefault();
      if (state.dropdownOpen) {
        closeDropdown(true);
      } else {
        openDropdown();
      }
    } else if (e.key === "Escape") {
      e.preventDefault();
      if (state.dropdownOpen) {
        closeDropdown(true);
      } else {
        postIpc({ type: "cancel" });
      }
    }
  });

  // Rust -> JS bridge
  window.__orcaDrop = {
    onInit(data) {
      state.source = data.source || "";
      state.texts = data.texts || [];
      state.allImages = data.images || [];
      state.keptImages = new Set(state.allImages.map((img) => img.saved_name));
      state.lastTargetId = data.last_target_id || null;
      if (data.user_note) {
        el.noteInput.value = data.user_note;
      }
      renderPayloadPreview();
      renderSelectedHeader();
      setTimeout(() => el.noteInput.focus(), 20);
    },

    onSessions(report) {
      state.sessionsLoaded = true;
      el.refreshBtn.classList.remove("spinning");
      state.report = report || state.report;

      const entries = allEntries();
      const stillValid =
        state.selectedId && entries.some((e) => e.id === state.selectedId);
      if (!stillValid) {
        if (
          state.lastTargetId &&
          entries.some((e) => e.id === state.lastTargetId)
        ) {
          state.selectedId = state.lastTargetId;
        } else if (entries.length > 0) {
          state.selectedId = entries[0].id;
        } else {
          state.selectedId = null;
        }
      }

      renderSelectedHeader();
      if (state.dropdownOpen) {
        renderDropdownList();
      }
    },

    onDeliverError(message) {
      state.sending = false;
      showError(`投递失败：${message}`);
      updateSendEnabled();
      el.noteInput.focus();
    },
  };

  window.addEventListener("DOMContentLoaded", () => {
    el.noteInput.focus();
    postIpc({ type: "ready" });
  });
})();
