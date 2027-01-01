// Fine-grained glitch-free Solid-style signals + TSX -> Bevy `UiJsOp` runtime.
// Evaluated as `(emitOp) => ({ api, dispatchEvent })` so zero internal helpers
// leak onto `globalThis`.
(function (emitOp) {
  // --- Fine-grained glitch-free reactive signals (push-dirty / pull-versioned) ---
  let currentObserver = null;
  let currentOwner = null;
  let batchDepth = 0;
  let isFlushing = false;
  const pendingEffects = new Set();

  function createOwner(parent) {
    const owner = { cleanups: [], children: new Set(), parent };
    if (parent) parent.children.add(owner);
    return owner;
  }

  /** Ends everything that `owner` started. It can start something new after that. */
  function resetOwner(owner) {
    for (const child of Array.from(owner.children)) disposeOwner(child);
    const cleanups = owner.cleanups.splice(0);
    for (let i = cleanups.length - 1; i >= 0; i--) {
      // The others still have to run if one fails.
      try { cleanups[i](); } catch (error) { console.error("cleanup failed:", error); }
    }
  }

  function disposeOwner(owner) {
    if (!owner) return;
    resetOwner(owner);
    if (owner.parent) owner.parent.children.delete(owner);
  }

  function onCleanup(fn) {
    if (currentOwner && typeof fn === "function") currentOwner.cleanups.push(fn);
  }

  function runWithOwner(owner, fn) {
    const prev = currentOwner;
    currentOwner = owner;
    try { return fn(); } finally { currentOwner = prev; }
  }

  function untrack(fn) {
    const prev = currentObserver;
    currentObserver = null;
    try { return fn(); } finally { currentObserver = prev; }
  }

  /** Runs `fn` with a function that ends all effects, memos and cleanups that `fn` starts. */
  function createRoot(fn) {
    const owner = createOwner(null);
    return runWithOwner(owner, () => untrack(() => fn(() => disposeOwner(owner))));
  }

  function linkDep(source) {
    if (!currentObserver) return;
    source.subscribers.add(currentObserver);
    currentObserver.deps.set(source, source.version);
  }

  function clearDeps(observer) {
    for (const source of observer.deps.keys()) {
      source.subscribers.delete(observer);
    }
    observer.deps.clear();
  }

  function notifySubscribers(subscribers) {
    for (const sub of Array.from(subscribers)) {
      if (sub.kind === "memo") {
        if (!sub.dirty) {
          sub.dirty = true;
          notifySubscribers(sub.subscribers);
        }
      } else if (!sub.disposed) {
        pendingEffects.add(sub);
      }
    }
  }

  function depsChanged(observer) {
    for (const [source, seenVersion] of observer.deps) {
      if (source.kind === "memo") source.ensureFresh();
      if (source.version !== seenVersion) return true;
    }
    return false;
  }

  function flushEffects() {
    if (isFlushing) return;
    isFlushing = true;
    try {
      while (pendingEffects.size > 0) {
        const list = Array.from(pendingEffects);
        pendingEffects.clear();
        for (const eff of list) {
          if (!eff.disposed && depsChanged(eff)) eff.run();
        }
      }
    } finally {
      isFlushing = false;
    }
  }

  function batch(fn) {
    batchDepth += 1;
    try { return fn(); } finally {
      batchDepth -= 1;
      if (batchDepth === 0) flushEffects();
    }
  }

  function signal(initial) {
    let value = initial;
    const source = { kind: "signal", version: 0, subscribers: new Set() };
    const read = () => {
      linkDep(source);
      return value;
    };
    read.peek = () => value;
    read.set = (next) => {
      if (Object.is(value, next)) return;
      value = next;
      source.version += 1;
      notifySubscribers(source.subscribers);
      if (batchDepth === 0) flushEffects();
    };
    read.update = (fn) => read.set(fn(value));
    return read;
  }

  function effect(fn) {
    const owner = createOwner(currentOwner);
    const eff = {
      kind: "effect",
      disposed: false,
      deps: new Map(),
      run() {
        clearDeps(eff);
        resetOwner(owner);
        const prevObs = currentObserver;
        currentObserver = eff;
        try { runWithOwner(owner, fn); } finally { currentObserver = prevObs; }
      },
    };
    const dispose = () => {
      if (eff.disposed) return;
      eff.disposed = true;
      pendingEffects.delete(eff);
      clearDeps(eff);
      disposeOwner(owner);
    };
    onCleanup(dispose);
    eff.run();
    return dispose;
  }

  function memo(fn) {
    const owner = createOwner(currentOwner);
    const node = {
      kind: "memo",
      version: 0,
      dirty: true,
      initialized: false,
      value: undefined,
      deps: new Map(),
      subscribers: new Set(),
      ensureFresh() {
        if (!node.dirty) return;
        if (node.initialized && !depsChanged(node)) {
          node.dirty = false;
          return;
        }
        clearDeps(node);
        resetOwner(owner);
        const prevObs = currentObserver;
        currentObserver = node;
        let next;
        try {
          next = runWithOwner(owner, fn);
        } finally {
          currentObserver = prevObs;
        }
        node.dirty = false;
        if (!node.initialized || !Object.is(node.value, next)) {
          node.value = next;
          node.version += 1;
        }
        node.initialized = true;
      },
    };
    onCleanup(() => {
      clearDeps(node);
      node.subscribers.clear();
      disposeOwner(owner);
    });
    const read = () => {
      node.ensureFresh();
      linkDep(node);
      return node.value;
    };
    read.peek = () => {
      node.ensureFresh();
      return node.value;
    };
    return read;
  }

  // --- Style normalization for inline `style={{ ... }}` ---
  function normLen(v) {
    if (v == null) return null;
    if (typeof v === "number") return { px: v };
    if (v === "auto") return "auto";
    if (typeof v === "string") {
      const s = v.trim();
      if (s.endsWith("%")) return { percent: parseFloat(s) || 0 };
      if (s.endsWith("rem")) return { px: (parseFloat(s) || 0) * 16 };
      if (s.endsWith("px")) return { px: parseFloat(s) || 0 };
      const n = parseFloat(s);
      if (!Number.isNaN(n)) return { px: n };
    }
    return null;
  }

  function normEdges(v) {
    const len = normLen(v);
    if (len) return { top: len, right: len, bottom: len, left: len };
    if (v && typeof v === "object") {
      return {
        top: normLen(v.top),
        right: normLen(v.right),
        bottom: normLen(v.bottom),
        left: normLen(v.left),
      };
    }
    return {};
  }

  function mergeEdgeFields(base, top, right, bottom, left, x, y) {
    const out = normEdges(base);
    const lx = normLen(x);
    const ly = normLen(y);
    if (lx) { out.left = lx; out.right = lx; }
    if (ly) { out.top = ly; out.bottom = ly; }
    if (top != null) out.top = normLen(top);
    if (right != null) out.right = normLen(right);
    if (bottom != null) out.bottom = normLen(bottom);
    if (left != null) out.left = normLen(left);
    return out;
  }

  function normOverflow(v) {
    if (v === "auto") return "scroll";
    if (v === "visible" || v === "clip" || v === "hidden" || v === "scroll") return v;
    return null;
  }

  function parseHex(s) {
    if (typeof s !== "string") return null;
    const h = s.trim();
    if (!h.startsWith("#")) return null;
    const hex = h.slice(1);
    if (hex.length === 3) {
      return [
        (parseInt(hex[0], 16) * 17) / 255,
        (parseInt(hex[1], 16) * 17) / 255,
        (parseInt(hex[2], 16) * 17) / 255,
        1,
      ];
    }
    if (hex.length === 4) {
      return [
        (parseInt(hex[0], 16) * 17) / 255,
        (parseInt(hex[1], 16) * 17) / 255,
        (parseInt(hex[2], 16) * 17) / 255,
        (parseInt(hex[3], 16) * 17) / 255,
      ];
    }
    if (hex.length === 6) {
      return [
        parseInt(hex.slice(0, 2), 16) / 255,
        parseInt(hex.slice(2, 4), 16) / 255,
        parseInt(hex.slice(4, 6), 16) / 255,
        1,
      ];
    }
    if (hex.length === 8) {
      return [
        parseInt(hex.slice(0, 2), 16) / 255,
        parseInt(hex.slice(2, 4), 16) / 255,
        parseInt(hex.slice(4, 6), 16) / 255,
        parseInt(hex.slice(6, 8), 16) / 255,
      ];
    }
    return null;
  }

  function normColor(v) {
    if (Array.isArray(v) && v.length === 4) return v;
    if (v === "white") return [1, 1, 1, 1];
    if (v === "black") return [0, 0, 0, 1];
    if (v === "transparent") return [0, 0, 0, 0];
    return parseHex(v);
  }

  function normalizeStyle(raw) {
    if (!raw || typeof raw !== "object") return {};
    const out = {};
    if (raw.display != null) out.display = raw.display;
    if (raw.hidden != null) out.hidden = !!raw.hidden;
    if (raw.position != null) out.position = raw.position;
    if (raw.zIndex != null) out.zIndex = Math.trunc(Number(raw.zIndex));
    if (raw.overflow != null) {
      const ov = normOverflow(raw.overflow);
      if (ov) { out.overflowX = ov; out.overflowY = ov; }
    }
    if (raw.overflowX != null) {
      const ov = normOverflow(raw.overflowX);
      if (ov) out.overflowX = ov;
    }
    if (raw.overflowY != null) {
      const ov = normOverflow(raw.overflowY);
      if (ov) out.overflowY = ov;
    }
    if (raw.gridColumns != null) out.gridColumns = Math.max(1, Math.trunc(Number(raw.gridColumns)));
    if (raw.flexDirection != null) out.flexDirection = raw.flexDirection;
    if (raw.flexWrap != null) out.flexWrap = !!raw.flexWrap;
    if (raw.flexGrow != null) out.flexGrow = Number(raw.flexGrow);
    if (raw.flexShrink != null) out.flexShrink = Number(raw.flexShrink);
    if (raw.alignItems != null) out.alignItems = raw.alignItems;
    if (raw.alignSelf != null) out.alignSelf = raw.alignSelf;
    if (raw.justifyContent != null) out.justifyContent = raw.justifyContent;
    if (raw.gap != null) out.gap = normLen(raw.gap);
    if (raw.rowGap != null) out.rowGap = normLen(raw.rowGap);
    if (raw.columnGap != null) out.columnGap = normLen(raw.columnGap);
    if (raw.width != null) out.width = normLen(raw.width);
    if (raw.height != null) out.height = normLen(raw.height);
    if (raw.minWidth != null) out.minWidth = normLen(raw.minWidth);
    if (raw.minHeight != null) out.minHeight = normLen(raw.minHeight);
    if (raw.maxWidth != null) out.maxWidth = normLen(raw.maxWidth);
    if (raw.maxHeight != null) out.maxHeight = normLen(raw.maxHeight);
    if (
      raw.inset != null || raw.top != null || raw.right != null ||
      raw.bottom != null || raw.left != null
    ) {
      out.inset = mergeEdgeFields(raw.inset, raw.top, raw.right, raw.bottom, raw.left, null, null);
    }
    if (
      raw.padding != null || raw.paddingX != null || raw.paddingY != null ||
      raw.paddingHorizontal != null || raw.paddingVertical != null ||
      raw.paddingTop != null || raw.paddingRight != null ||
      raw.paddingBottom != null || raw.paddingLeft != null
    ) {
      out.padding = mergeEdgeFields(
        raw.padding, raw.paddingTop, raw.paddingRight, raw.paddingBottom, raw.paddingLeft,
        raw.paddingX ?? raw.paddingHorizontal, raw.paddingY ?? raw.paddingVertical,
      );
    }
    if (
      raw.margin != null || raw.marginX != null || raw.marginY != null ||
      raw.marginHorizontal != null || raw.marginVertical != null ||
      raw.marginTop != null || raw.marginRight != null ||
      raw.marginBottom != null || raw.marginLeft != null
    ) {
      out.margin = mergeEdgeFields(
        raw.margin, raw.marginTop, raw.marginRight, raw.marginBottom, raw.marginLeft,
        raw.marginX ?? raw.marginHorizontal, raw.marginY ?? raw.marginVertical,
      );
    }
    if (
      raw.borderWidth != null || raw.borderTopWidth != null || raw.borderRightWidth != null ||
      raw.borderBottomWidth != null || raw.borderLeftWidth != null
    ) {
      out.borderWidth = mergeEdgeFields(
        raw.borderWidth, raw.borderTopWidth, raw.borderRightWidth,
        raw.borderBottomWidth, raw.borderLeftWidth, null, null,
      );
    }
    if (raw.borderRadius != null) out.borderRadius = Number(raw.borderRadius);
    if (raw.backgroundColor != null) out.backgroundColor = normColor(raw.backgroundColor);
    if (raw.borderColor != null) out.borderColor = normColor(raw.borderColor);
    if (raw.color != null) out.color = normColor(raw.color);
    if (raw.fontSize != null) out.fontSize = Number(raw.fontSize);
    if (raw.fontWeight != null) out.fontWeight = Number(raw.fontWeight);
    if (raw.fontStyle != null) out.fontStyle = raw.fontStyle;
    if (raw.textAlign != null) out.textAlign = raw.textAlign;
    if (raw.wordBreak != null) out.wordBreak = raw.wordBreak;
    if (raw.whiteSpace != null) out.whiteSpace = raw.whiteSpace;
    return out;
  }

  // --- Node allocation, event table & mounting ---
  let nextNodeId = 1;
  const handlers = new Map();
  // The nodes of all texts and their parts.
  const textNodes = new Set();
  // The owners of the views in each entity. `null` stands for the script's own entity.
  const mountOwners = new Map();

  /** Returns the ID for a new node, which is removed when the current owner ends. */
  function allocId() {
    const id = nextNodeId++;
    onCleanup(() => emitOp(JSON.stringify({ RemoveNode: { id } })));
    return id;
  }

  // Inside a text, everything is a part of it.
  function allocNode(tag, parentId) {
    const id = allocId();
    const isPart = textNodes.has(parentId);
    if (isPart || tag === "Text") textNodes.add(id);
    emitOp(JSON.stringify({ CreateNode: { id, tag: isPart ? "TextSpan" : tag } }));
    onCleanup(() => {
      handlers.delete(id);
      textNodes.delete(id);
    });
    return id;
  }

  function bindValue(value, apply) {
    if (typeof value === "function") {
      effect(() => apply(value()));
    } else if (value !== undefined) {
      apply(value);
    }
  }

  function flattenText(children) {
    if (children == null || typeof children === "boolean") return "";
    if (Array.isArray(children)) return children.map(flattenText).join("");
    if (typeof children === "function") return flattenText(children());
    return String(children);
  }

  function hasFunctionChild(children) {
    if (typeof children === "function") return true;
    if (Array.isArray(children)) return children.some(hasFunctionChild);
    return false;
  }

  function hasElementChild(children) {
    if (Array.isArray(children)) return children.some(hasElementChild);
    return Boolean(children?.__uiElement);
  }

  function applyCommonProps(id, props) {
    if (!props) return;
    if (props.className !== undefined) {
      bindValue(props.className, (cls) => {
        emitOp(JSON.stringify({ SetClass: { id, class_name: String(cls ?? "") } }));
      });
    }
    if (props.style !== undefined) {
      bindValue(props.style, (st) => {
        emitOp(JSON.stringify({ SetStyle: { id, style: normalizeStyle(st) } }));
      });
    }
    if (props.disabled !== undefined) {
      bindValue(props.disabled, (d) => {
        emitOp(JSON.stringify({ SetDisabled: { id, disabled: !!d } }));
      });
    }
  }

  /** Returns what `ref` gets. */
  function createHandle(id, type) {
    const handle = {
      scrollIntoView: () => emitOp(JSON.stringify({ ScrollIntoView: { id } })),
    };
    if (type === "Scroll") {
      handle.scrollToEnd = () => emitOp(JSON.stringify({ ScrollToEnd: { id } }));
      handle.scrollToPrevious = () => emitOp(JSON.stringify({ ScrollToStop: { id, is_next: false } }));
      handle.scrollToNext = () => emitOp(JSON.stringify({ ScrollToStop: { id, is_next: true } }));
    }
    return handle;
  }

  function mountChild(parentId, child, beforeId) {
    if (child == null || typeof child === "boolean") return [];
    if (Array.isArray(child)) {
      const ids = [];
      for (const item of child) ids.push(...mountChild(parentId, item, beforeId));
      return ids;
    }
    if (typeof child === "string" || typeof child === "number") {
      const id = allocNode("Text", parentId);
      emitOp(JSON.stringify({ SetText: { id, text: String(child) } }));
      attach(parentId, id, beforeId);
      return [id];
    }
    if (typeof child === "function") {
      const slotId = allocNode("Fragment", parentId);
      attach(parentId, slotId, beforeId);
      const slotOwner = currentOwner;
      let subOwner = null;
      let textNodeId = null;
      effect(() => {
        const val = child();
        if (typeof val === "string" || typeof val === "number") {
          if (textNodeId != null) {
            emitOp(JSON.stringify({ SetText: { id: textNodeId, text: String(val) } }));
            return;
          }
          if (subOwner) { disposeOwner(subOwner); subOwner = null; }
          subOwner = createOwner(slotOwner);
          runWithOwner(subOwner, () => {
            textNodeId = allocNode("Text", slotId);
            emitOp(JSON.stringify({ SetText: { id: textNodeId, text: String(val) } }));
            attach(slotId, textNodeId, null);
          });
          return;
        }
        if (subOwner) { disposeOwner(subOwner); subOwner = null; textNodeId = null; }
        if (val != null && typeof val !== "boolean") {
          subOwner = createOwner(slotOwner);
          runWithOwner(subOwner, () => untrack(() => mountChild(slotId, val, null)));
        }
      });
      return [slotId];
    }
    if (child && child.__uiElement) {
      return mountElement(parentId, child, beforeId);
    }
    return [];
  }

  function attach(parentId, childId, beforeId) {
    if (beforeId != null) {
      emitOp(JSON.stringify({ InsertBefore: { parent: parentId, child: childId, before: beforeId } }));
    } else {
      emitOp(JSON.stringify({ AppendChild: { parent: parentId, child: childId } }));
    }
  }

  /** Returns the items of a `<For>` or `<List>`, each with the key that says which is which. */
  function readItems({ each, key }) {
    const items = typeof each === "function" ? each() : each;
    if (!Array.isArray(items)) return [];
    return items.map((item, index) => {
      if (typeof key === "function") return { item, key: key(item, index) };
      if (typeof key === "string" && item && typeof item === "object") return { item, key: item[key] };
      return { item, key: item };
    });
  }

  /**
   * Returns a function that lets the node `slotId` show some items in their order, and takes the
   * index of the first one too. Items that it already shows keep their views.
   */
  function createItemViews(slotId, renderItem) {
    const itemsOwner = currentOwner;
    let entries = [];
    return (items, firstIndex) => {
      const oldQueues = new Map();
      for (const entry of entries) {
        let q = oldQueues.get(entry.key);
        if (!q) { q = []; oldQueues.set(entry.key, q); }
        q.push(entry);
      }
      const nextEntries = [];
      const reused = new Set();
      if (typeof renderItem === "function") {
        for (let i = 0; i < items.length; i++) {
          const { item, key } = items[i];
          const q = oldQueues.get(key);
          if (q && q.length > 0) {
            const reusedEntry = q.shift();
            reused.add(reusedEntry.slotId);
            nextEntries.push(reusedEntry);
          } else {
            const itemOwner = createOwner(itemsOwner);
            let itemSlotId;
            runWithOwner(itemOwner, () => {
              itemSlotId = allocNode("Fragment", slotId);
              untrack(() => mountChild(itemSlotId, renderItem(item, firstIndex + i), null));
            });
            nextEntries.push({ key, slotId: itemSlotId, owner: itemOwner });
          }
        }
      }
      // Dispose removed items first so surviving order matches remaining children.
      for (const q of oldQueues.values()) {
        for (const entry of q) disposeOwner(entry.owner);
      }
      // Go from the last item to the first, and attach those that are not in front of the one
      // after them yet. `unplaced` ends with the last item that is still where it was before.
      const unplaced = entries.filter((entry) => reused.has(entry.slotId));
      const moved = new Set();
      let anchor = null;
      for (let i = nextEntries.length - 1; i >= 0; i--) {
        const entry = nextEntries[i];
        while (moved.has(unplaced.at(-1))) unplaced.pop();
        if (unplaced.at(-1) === entry) {
          unplaced.pop();
        } else {
          attach(slotId, entry.slotId, anchor);
          moved.add(entry);
        }
        anchor = entry.slotId;
      }
      entries = nextEntries;
    };
  }

  /**
   * Tells the list `id` how to get from `items` to `nextItems`. It remembers how high each item is,
   * so those that are in both stay. Returns whether anything changed.
   */
  function spliceItems(id, items, nextItems, isStop) {
    const keys = new Set(items.map(({ key }) => key));
    const nextKeys = new Set(nextItems.map(({ key }) => key));
    let hasChanged = false;
    let index = 0;
    let nextIndex = 0;
    while (index < items.length || nextIndex < nextItems.length) {
      const firstRemoved = index;
      const start = nextIndex;
      while (items[index]?.key !== nextItems[nextIndex]?.key) {
        const isGone = index < items.length && !nextKeys.has(items[index].key);
        const isNew = nextIndex < nextItems.length && !keys.has(nextItems[nextIndex].key);
        // An item that moved is neither, so it is removed in one place and added in the other.
        if (index < items.length && (isGone || !isNew)) index += 1;
        if (nextIndex < nextItems.length && !isGone) nextIndex += 1;
      }
      const removed = index - firstRemoved;
      const stops = nextItems.slice(start, nextIndex).map(({ item }) => Boolean(isStop?.(item)));
      if (removed > 0 || stops.length > 0) {
        emitOp(JSON.stringify({ SpliceItems: { id, start, removed, stops } }));
        hasChanged = true;
      }
      index += 1;
      nextIndex += 1;
    }
    return hasChanged;
  }

  function mountElement(parentId, el, beforeId) {
    const { type, props = {} } = el;
    if (type === Fragment) {
      return mountChild(parentId, props.children, beforeId);
    }
    if (type === Show) {
      const slotId = allocNode("Fragment", parentId);
      attach(parentId, slotId, beforeId);
      const showOwner = currentOwner;
      let subOwner = null;
      let hasMounted = false;
      let prevKey;
      const isFnChild = typeof props.children === "function";
      effect(() => {
        const raw = typeof props.when === "function" ? props.when() : props.when;
        const truthy = Boolean(raw);
        const nextKey = isFnChild ? (truthy ? raw : false) : truthy;
        if (hasMounted && Object.is(prevKey, nextKey)) return;
        hasMounted = true;
        prevKey = nextKey;
        if (subOwner) { disposeOwner(subOwner); subOwner = null; }
        subOwner = createOwner(showOwner);
        const branch = truthy
          ? (isFnChild ? untrack(() => props.children(raw)) : props.children)
          : props.fallback;
        runWithOwner(subOwner, () => untrack(() => mountChild(slotId, branch, null)));
      });
      return [slotId];
    }
    if (type === For) {
      const slotId = allocNode("Fragment", parentId);
      attach(parentId, slotId, beforeId);
      const showItems = createItemViews(slotId, props.children);
      effect(() => showItems(readItems(props), 0));
      return [slotId];
    }
    if (type === List) {
      const listId = allocNode("List", parentId);
      attach(parentId, listId, beforeId);
      const [, slotId] = ["View", "Fragment", "View"].map((tag) => {
        const id = allocNode(tag, listId);
        attach(listId, id, null);
        return id;
      });
      const showItems = createItemViews(slotId, props.children);
      let items = [];
      let shown = [0, 0];
      const onShow = () => untrack(() => props.onShow?.(...shown));
      effect(() => {
        const nextItems = readItems(props);
        const hasChanged = untrack(() => spliceItems(listId, items, nextItems, props.isStop));
        items = nextItems;
        // If they changed, `onShowItems` comes next.
        if (!hasChanged) onShow();
      });
      handlers.set(listId, {
        onShowItems(range) {
          shown = range;
          const [start, end] = range;
          showItems(items.slice(start, end), start);
          onShow();
        },
      });
      return [listId];
    }
    if (typeof type === "function") {
      const rendered = untrack(() => type(props));
      return mountChild(parentId, rendered, beforeId);
    }
    if (type === "Embed") {
      const id = allocId();
      emitOp(JSON.stringify({ Embed: { id, entity: props.entity } }));
      attach(parentId, id, beforeId);
      return [id];
    }

    // Native Bevy tag ("View", "Text", "Button", "Input", "TextArea", "Checkbox", "Slider", "SliderThumb", "Scroll")
    const id = allocNode(type, parentId);
    applyCommonProps(id, props);
    props.ref?.(createHandle(id, type));

    if (type === "Text") {
      if (hasElementChild(props.children)) {
        mountChild(id, props.children, null);
      } else if (hasFunctionChild(props.children)) {
        effect(() => {
          emitOp(JSON.stringify({ SetText: { id, text: flattenText(props.children) } }));
        });
      } else {
        emitOp(JSON.stringify({ SetText: { id, text: flattenText(props.children) } }));
      }
    } else {
      if (type === "Button" && typeof props.onPress === "function") {
        handlers.set(id, { onPress: props.onPress });
      } else if (type === "Input" || type === "TextArea") {
        // The text in the field, as far as this script knows.
        let text = "";
        handlers.set(id, {
          onChange(value) {
            if (value === text) return;
            text = value;
            props.onChange?.(text);
          },
          onSubmit: () => props.onSubmit?.(text),
        });
        bindValue(props.value, (v) => {
          const value = String(v ?? "");
          if (value === text) return;
          text = value;
          emitOp(JSON.stringify({ SetValue: { id, value } }));
        });
        bindValue(props.placeholder, (v) => {
          emitOp(JSON.stringify({ SetPlaceholder: { id, placeholder: String(v ?? "") } }));
        });
        if (type === "TextArea") {
          bindValue(props.maxLines, (lines) => {
            emitOp(JSON.stringify({ SetMaxLines: { id, max_lines: lines ?? null } }));
          });
        }
        if (props.autoFocus) emitOp(JSON.stringify({ AutoFocus: { id } }));
      } else if (type === "Scroll") {
        if (props.stickToEnd) emitOp(JSON.stringify({ StickToEnd: { id } }));
      } else if (type === "Checkbox") {
        if (typeof props.onChange === "function") handlers.set(id, { onChange: props.onChange });
        if (props.checked !== undefined) {
          bindValue(props.checked, (checked) => {
            emitOp(JSON.stringify({ SetChecked: { id, checked: !!checked } }));
          });
        }
      } else if (type === "Slider") {
        if (typeof props.onChange === "function") handlers.set(id, { onChange: props.onChange });
        const readSlider = () => {
          const min = Number(typeof props.min === "function" ? props.min() : (props.min ?? 0));
          const max = Number(typeof props.max === "function" ? props.max() : (props.max ?? 1));
          const rawStep = typeof props.step === "function" ? props.step() : props.step;
          const step = rawStep != null ? Number(rawStep) : null;
          const rawVal = typeof props.value === "function" ? props.value() : (props.value ?? min);
          const value = Number(rawVal);
          emitOp(JSON.stringify({ SetSlider: { id, min, max, step, value } }));
        };
        if (
          typeof props.min === "function" ||
          typeof props.max === "function" ||
          typeof props.step === "function" ||
          typeof props.value === "function"
        ) {
          effect(readSlider);
        } else {
          readSlider();
        }
      }
      mountChild(id, props.children, null);
    }

    attach(parentId, id, beforeId);
    return [id];
  }

  function jsx(type, props, key) {
    const p = props || {};
    if (key !== undefined && p.key === undefined) {
      return { __uiElement: true, type, props: { ...p, key } };
    }
    return { __uiElement: true, type, props: p };
  }

  function View(props) { return jsx("View", props); }
  function Text(props) { return jsx("Text", props); }
  function Embed(props) { return jsx("Embed", props); }
  function Scroll(props) { return jsx("Scroll", props); }
  function Button(props) { return jsx("Button", props); }
  function Input(props) { return jsx("Input", props); }
  function TextArea(props) { return jsx("TextArea", props); }
  function Checkbox(props) { return jsx("Checkbox", props); }
  function Slider(props) { return jsx("Slider", props); }
  function SliderThumb(props) { return jsx("SliderThumb", props); }
  function Show(props) { return jsx(Show, props); }
  function For(props) { return jsx(For, props); }
  function List(props) { return jsx(List, props); }
  function Fragment(props) { return jsx(Fragment, props); }

  function mount(rootFn, entity = null) {
    const owner = createOwner(currentOwner);
    const owners = mountOwners.get(entity) ?? new Set();
    mountOwners.set(entity, owners.add(owner));
    runWithOwner(owner, () => {
      onCleanup(() => {
        owners.delete(owner);
        if (owners.size === 0) mountOwners.delete(entity);
      });
      const tree = typeof rootFn === "function" ? rootFn() : rootFn;
      const id = allocId();
      emitOp(JSON.stringify({ Mount: { id, entity } }));
      mountChild(id, tree, null);
    });
  }

  function unmount(entity) {
    for (const owner of Array.from(mountOwners.get(entity) ?? [])) disposeOwner(owner);
  }

  // `target` is an entity for "unmount", and a node ID for all others.
  function dispatchEvent(kind, target, value) {
    if (kind === "unmount") {
      unmount(target);
      return;
    }
    const entry = handlers.get(target);
    if (!entry) return;
    if (kind === "press" && typeof entry.onPress === "function") entry.onPress();
    else if (kind === "change" && typeof entry.onChange === "function") entry.onChange(value);
    else if (kind === "submit" && typeof entry.onSubmit === "function") entry.onSubmit();
    else if (kind === "show_items") entry.onShowItems(value);
  }

  const api = {
    signal, memo, effect, batch, untrack, onCleanup, createRoot, mount,
    jsx, jsxs: jsx, Fragment,
    View, Text, Embed, Scroll, Button, Input, TextArea, Checkbox, Slider, SliderThumb, Show, For,
    List,
  };
  return { api, dispatchEvent };
})
