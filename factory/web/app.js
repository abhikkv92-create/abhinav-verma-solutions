(function () {
  "use strict";

  var pageTitle = document.getElementById("page-title");
  var summaryEl = document.getElementById("summary");
  var checkedEl = document.getElementById("checked");
  var offlineEl = document.getElementById("offline");
  var recordErrorEl = document.getElementById("record-error");
  var recordErrorText = document.getElementById("record-error-text");
  var ideaForm = document.getElementById("idea-form");
  var ideaAppSelect = document.getElementById("idea-app");
  var ideaInput = document.getElementById("idea");
  var quickInput = document.getElementById("quick");
  var startBtn = document.getElementById("start-btn");
  var ideaStatus = document.getElementById("idea-status");
  var needsBody = document.getElementById("needs-body");
  var moreEl = document.getElementById("more");
  var decisionStatus = document.getElementById("decision-status");
  var projectsEl = document.getElementById("projects");
  var upkeepEl = document.getElementById("upkeep");
  var usageEl = document.getElementById("usage");
  var doneEl = document.getElementById("done");
  var appsSection = document.getElementById("apps-section");
  var appsEl = document.getElementById("apps");
  var pausedSection = document.getElementById("paused-section");
  var pausedEl = document.getElementById("paused");

  var CODE_TEXT = {
    changed: "This card changed. Please read it again.",
    reload: "This page is out of date. Loading it again.",
    busy: "Already answered. Wait a moment or undo.",
    late: "Too late to undo this decision.",
    gone: "This decision is no longer open.",
    reserved: "This decision must be approved in chat."
  };

  var snapshot = null;
  var token = "";
  var busy = false;
  var refreshPromise = null;
  var fetchedAt = Date.now();
  var noteOpenFor = null;
  var noteText = "";
  var upkeepOpen = false;
  var decisionSig = null;
  var decisionStatusFor = null;
  var decisionFocusPending = null;
  var sectionSigs = {
    projects: null,
    upkeep: null,
    usage: null,
    done: null,
    apps: null,
    paused: null
  };

  var params = new URLSearchParams(window.location.search);
  if (params.get("in") === "panel") {
    document.body.classList.add("in-panel");
  }

  function make(tag, className, text) {
    var node = document.createElement(tag);
    if (className) {
      node.className = className;
    }
    if (text !== undefined && text !== null) {
      node.textContent = String(text);
    }
    return node;
  }

  function clear(node) {
    node.textContent = "";
  }

  function textOrUnknown(value) {
    if (value === null || value === undefined) {
      return "Not measured yet";
    }
    var text = String(value).trim();
    return text === "" || text === "unknown" ? "Not measured yet" : text;
  }

  function numberOrUnknown(value) {
    return typeof value === "number" && isFinite(value) ? value : null;
  }

  function formatUsd(value) {
    if (typeof value !== "number" || !isFinite(value)) {
      return "unknown";
    }
    var rounded = Math.round(value * 100) / 100;
    var abs = Math.abs(rounded);
    var body = abs === Math.round(abs) ? String(Math.round(abs)) : abs.toFixed(2);
    return (rounded < 0 ? "-$" : "$") + body;
  }

  function formatProjectCost(value, limit) {
    if (typeof value !== "number" || !isFinite(value)) {
      return "Not measured yet";
    }
    var spent = (value < 0 ? "-$" : "$") + Math.abs(value).toFixed(2);
    if (typeof limit === "number" && isFinite(limit)) {
      return spent + " of $" + Math.abs(limit).toFixed(2);
    }
    return spent;
  }

  function minutesAgo(seconds) {
    var mins = Math.floor(Math.max(0, seconds) / 60);
    if (mins < 1) {
      return "just now";
    }
    return mins + (mins === 1 ? " minute ago" : " minutes ago");
  }

  function relativeAge(seconds) {
    if (typeof seconds !== "number" || !isFinite(seconds)) {
      return "Not measured yet";
    }
    var s = Math.max(0, Math.floor(seconds));
    if (s < 60) {
      return "just now";
    }
    if (s < 3600) {
      var m = Math.floor(s / 60);
      return m + (m === 1 ? " minute ago" : " minutes ago");
    }
    if (s < 86400) {
      var h = Math.floor(s / 3600);
      return h + (h === 1 ? " hour ago" : " hours ago");
    }
    var d = Math.floor(s / 86400);
    return d + (d === 1 ? " day ago" : " days ago");
  }

  function normalizeLevel(level) {
    if (level === "ok" || level === "warn" || level === "bad") {
      return level;
    }
    return "plain";
  }

  function levelDotClass(level) {
    var normalized = normalizeLevel(level);
    return normalized === "plain" ? "dot" : "dot " + normalized;
  }

  function levelWord(level) {
    var normalized = normalizeLevel(level);
    if (normalized === "ok") {
      return "Fine";
    }
    if (normalized === "warn") {
      return "Needs a look";
    }
    if (normalized === "bad") {
      return "Broken";
    }
    return "Not checked";
  }

  function plainForCode(code, serverMsg) {
    if (Object.prototype.hasOwnProperty.call(CODE_TEXT, code)) {
      return CODE_TEXT[code];
    }
    if (typeof serverMsg === "string" && serverMsg.trim() !== "") {
      return serverMsg.trim();
    }
    return "Something went wrong. Please try again.";
  }

  function showOffline(show) {
    offlineEl.hidden = !show;
  }

  function recordErrorMessage() {
    if (!snapshot || !snapshot.engine || typeof snapshot.engine.error !== "string") {
      return "";
    }
    return snapshot.engine.error;
  }

  function applyRecordError() {
    var message = recordErrorMessage();
    var damaged = message !== "";
    recordErrorText.textContent = message;
    recordErrorEl.hidden = !damaged;
    if (document.body && document.body.classList) {
      document.body.classList.toggle("record-damaged", damaged);
    }
    startBtn.hidden = damaged;
    var buttons = needsBody.querySelectorAll("button");
    for (var i = 0; i < buttons.length; i++) {
      buttons[i].hidden = damaged;
    }
  }

  function setStatus(node, text) {
    node.textContent = text || "";
  }

  function setDecisionStatus(text, signature) {
    decisionStatus.textContent = text || "";
    decisionStatusFor = text ? (signature === undefined ? decisionSig : signature) : null;
  }

  function makeRow(name, what, level, stageText) {
    var row = make("div", "row");
    row.appendChild(make("div", "row-name", textOrUnknown(name)));
    row.appendChild(make("div", "row-what", textOrUnknown(what)));

    var stage = make("div", "row-stage");
    var dot = make("span", levelDotClass(level));
    dot.setAttribute("aria-hidden", "true");
    stage.appendChild(dot);
    stage.appendChild(make("span", "", stageText));
    row.appendChild(stage);
    return row;
  }

  function appendRows(container, rows, emptyText) {
    clear(container);
    if (!rows.length) {
      container.appendChild(make("p", "empty", emptyText));
      return;
    }
    rows.forEach(function (row) {
      container.appendChild(makeRow(row.name, row.what, row.level, row.stage));
    });
  }

  function waitingCount() {
    if (!snapshot) {
      return null;
    }
    var value = numberOrUnknown(snapshot.waiting);
    if (value === null || value < 0) {
      return null;
    }
    return Math.floor(value);
  }

  function updateSummaryAndFreshness() {
    if (!snapshot) {
      return;
    }
    if (recordErrorMessage() !== "") {
      summaryEl.textContent = "The factory needs Hermes.";
    } else if (!snapshot.decision) {
      summaryEl.textContent = "Nothing needs you. You can close this.";
    } else {
      var waiting = waitingCount();
      if (waiting === null) {
        summaryEl.textContent = "A decision is waiting.";
      } else if (waiting >= 1) {
        summaryEl.textContent = (1 + waiting) + " decisions are waiting.";
      } else {
        summaryEl.textContent = "One decision is waiting.";
      }
    }

    var measured = snapshot.measured_at;
    var now = snapshot.now;
    if (typeof measured !== "number" || !isFinite(measured) || measured <= 0 || typeof now !== "number" || !isFinite(now)) {
      checkedEl.textContent = "Not measured yet";
      checkedEl.hidden = false;
      return;
    }
    var age = now - measured;
    if (age > 300) {
      checkedEl.textContent = "Last checked " + minutesAgo(age);
      checkedEl.hidden = false;
    } else {
      checkedEl.textContent = "";
      checkedEl.hidden = true;
    }
  }

  function pendingMessage(choice) {
    var paused = snapshot && snapshot.engine && snapshot.engine.paused === true;
    if (choice === "approve") {
      return paused ? "Started (will start after resume)." : "Started.";
    }
    if (choice === "reject") {
      return "Stopped. Nothing left behind.";
    }
    if (choice === "again") {
      return "Being rethought.";
    }
    return "Done.";
  }

  function focusAfterRender() {
    if (!decisionFocusPending) {
      return;
    }
    if (decisionFocusPending === "result") {
      var result = document.getElementById("result-line");
      if (result) {
        result.focus();
      }
    } else if (decisionFocusPending === "question") {
      var q = document.getElementById("ask-q");
      if (q) {
        q.focus();
      }
    }
    decisionFocusPending = null;
  }

  function renderMore() {
    if (!snapshot || !snapshot.decision) {
      moreEl.hidden = true;
      moreEl.textContent = "";
      return;
    }
    var waiting = waitingCount();
    if (waiting === null) {
      moreEl.textContent = "More after this: unknown";
      moreEl.hidden = false;
      return;
    }
    if (waiting <= 0) {
      moreEl.hidden = true;
      moreEl.textContent = "";
      return;
    }
    moreEl.textContent = waiting === 1 ? "1 more after this" : waiting + " more after this";
    moreEl.hidden = false;
  }

  function makeActionButton(label, primary, action) {
    var button = make("button", primary ? "btn primary" : "btn", label);
    button.type = "button";
    button.setAttribute("data-a", action);
    return button;
  }

  function openNote(decision) {
    noteOpenFor = decision.id;
    decisionSig = null;
    renderDecision(true);
    var input = document.getElementById("note-input");
    if (input) {
      input.focus();
    }
  }

  function cancelNote() {
    noteOpenFor = null;
    noteText = "";
    decisionSig = null;
    renderDecision(true);
    var q = document.getElementById("ask-q");
    if (q) {
      q.focus();
    }
  }

  function appendNoteForm(card, decision) {
    var form = make("form", "note-form");
    form.noValidate = true;

    var label = make("label", "", "What should change? Optional.");
    label.htmlFor = "note-input";
    form.appendChild(label);

    var input = make("textarea");
    input.id = "note-input";
    input.name = "note";
    input.rows = 3;
    input.maxLength = 1000;
    input.value = noteText;
    input.addEventListener("input", function () {
      noteText = input.value;
    });
    form.appendChild(input);

    var actions = make("div", "actions");
    var send = make("button", "btn primary", "Send back");
    send.type = "submit";
    actions.appendChild(send);

    var cancel = makeActionButton("Cancel", false, "cancel");
    cancel.addEventListener("click", cancelNote);
    actions.appendChild(cancel);
    form.appendChild(actions);

    form.addEventListener("submit", function (event) {
      event.preventDefault();
      if (busy) {
        return;
      }
      decide("again", noteText);
    });

    card.appendChild(form);
  }

  function renderDecision(force) {
    if (!snapshot) {
      return;
    }
    if (recordErrorMessage() !== "") {
      clear(needsBody);
      noteOpenFor = null;
      noteText = "";
      decisionSig = null;
      return;
    }
    var decision = snapshot.decision;
    if (noteOpenFor !== null) {
      if (!decision || noteOpenFor !== decision.id || decision.pending) {
        noteOpenFor = null;
        noteText = "";
      } else if (!force) {
        return;
      }
    }
    var signature = decision ? JSON.stringify(decision) : "null";

    if (!force && signature === decisionSig) {
      if (decisionStatusFor !== null && decisionStatusFor !== signature) {
        setDecisionStatus("", null);
      }
      return;
    }

    var previousSig = decisionSig;
    decisionSig = signature;
    if (decisionStatusFor !== null && decisionStatusFor !== signature) {
      setDecisionStatus("", null);
    }
    if (previousSig !== signature && decisionStatusFor !== signature) {
      decisionStatus.textContent = "";
      decisionStatusFor = null;
    }

    clear(needsBody);

    if (!decision) {
      var emptyCard = make("div", "card");
      var allClear = make("h3", "q", "All clear");
      allClear.tabIndex = -1;
      emptyCard.appendChild(allClear);
      emptyCard.appendChild(make("p", "advice", "The next card will appear here."));
      needsBody.appendChild(emptyCard);
      noteOpenFor = null;
      noteText = "";
      focusAfterRender();
      return;
    }

    if (decision.pending) {
      var result = make("div", "result");
      result.id = "result-line";
      result.setAttribute("role", "status");
      result.tabIndex = -1;

      result.appendChild(make("p", "result-msg", pendingMessage(decision.pending.choice)));

      var side = make("div", "result-side");
      var undo = makeActionButton("Undo", false, "undo");
      undo.id = "undo-btn";
      undo.disabled = busy;
      undo.addEventListener("click", function () {
        decide("undo", "");
      });
      side.appendChild(undo);
      var seconds = make("span", "seconds");
      seconds.id = "pending-seconds";
      side.appendChild(seconds);
      result.appendChild(side);

      needsBody.appendChild(result);
      updateCountdown();
      focusAfterRender();
      return;
    }

    var card = make("article", "card");
    var project = textOrUnknown(decision.project);
    card.appendChild(make("p", "proj", project));

    var question = textOrUnknown(decision.question);
    var q = make("h3", "q", question);
    q.id = "ask-q";
    q.tabIndex = -1;
    card.appendChild(q);

    var finding = make("div", "finding");
    finding.appendChild(make("p", "k", "What I found"));
    finding.appendChild(make("p", "v", textOrUnknown(decision.finding)));
    card.appendChild(finding);

    var adviceBlock = make("div", "advice-block");
    adviceBlock.appendChild(make("p", "k", "Advice"));
    var rawAdvice = textOrUnknown(decision.advice);
    var fallbackPrefix = "Hermes was not available.";
    if (rawAdvice.indexOf(fallbackPrefix) === 0) {
      adviceBlock.appendChild(make("p", "hermes-fallback", fallbackPrefix));
      var restAdvice = rawAdvice.slice(fallbackPrefix.length).trim();
      if (restAdvice) {
        adviceBlock.appendChild(make("p", "advice", restAdvice));
      }
    } else if (rawAdvice.indexOf("Go: ") === 0) {
      adviceBlock.appendChild(make("p", "hermes-advice", "Hermes says: Go \u2713"));
      adviceBlock.appendChild(make("p", "advice", rawAdvice.slice(4)));
    } else if (rawAdvice.indexOf("Change: ") === 0) {
      adviceBlock.appendChild(make("p", "hermes-advice", "Hermes says: Change \u21bb"));
      adviceBlock.appendChild(make("p", "advice", rawAdvice.slice(8)));
    } else if (rawAdvice.indexOf("Stop: ") === 0) {
      adviceBlock.appendChild(make("p", "hermes-advice", "Hermes says: Stop \u2715"));
      adviceBlock.appendChild(make("p", "advice", rawAdvice.slice(6)));
    } else {
      adviceBlock.appendChild(make("p", "advice", rawAdvice));
    }
    card.appendChild(adviceBlock);

    var facts = make("div", "facts");
    var factList = [
      ["Touches", decision.touches],
      ["To undo", decision.undo],
      ["Costs", decision.cost]
    ];
    factList.forEach(function (pair) {
      var fact = make("div", "fact");
      fact.appendChild(make("p", "k", pair[0]));
      fact.appendChild(make("p", "v", textOrUnknown(pair[1])));
      facts.appendChild(fact);
    });
    card.appendChild(facts);

    var reads = make("div", "reads");
    reads.appendChild(make("p", "k", "Read"));
    var readLinks = Array.isArray(decision.reads) ? decision.reads : [];
    if (!readLinks.length) {
      reads.appendChild(make("p", "v", "unknown"));
    } else {
      var list = make("ul");
      readLinks.forEach(function (item) {
        var li = make("li");
        var file = textOrUnknown(item.file);
        var link = make("a", "", textOrUnknown(item.label || item.file));
        link.href = "/file/" + encodeURIComponent(textOrUnknown(decision.slug)) + "/" + encodeURIComponent(file);
        link.target = "_blank";
        link.rel = "noopener";
        li.appendChild(link);
        list.appendChild(li);
      });
      reads.appendChild(list);
    }
    card.appendChild(reads);

    var reserved = decision.klass === "reserved";
    if (reserved) {
      var reservedBox = make("div", "reserved");
      reservedBox.appendChild(make("p", "k", "Answer Hermes in chat"));
      var sentenceText = "Yes, approve: " + question;
      var sentence = make("p", "reserved-sentence", sentenceText);
      sentence.id = "reserved-sentence";
      reservedBox.appendChild(sentence);

      var reservedRow = make("div", "reserved-row");
      var copyBtn = makeActionButton("Copy", false, "copy");
      copyBtn.addEventListener("click", function () {
        copyText(sentenceText, function (ok) {
          if (ok) {
            copyBtn.textContent = "Copied";
            setDecisionStatus("Copied.", decisionSig);
          } else {
            setDecisionStatus("Could not copy. Select the sentence and copy it.", decisionSig);
          }
        });
      });
      reservedRow.appendChild(copyBtn);
      reservedRow.appendChild(make("span", "hint", "Paste this to Hermes"));
      reservedBox.appendChild(reservedRow);
      card.appendChild(reservedBox);
    }

    if (noteOpenFor === decision.id) {
      appendNoteForm(card, decision);
    } else {
      var actions = make("div", "actions");
      if (!reserved) {
        var approve = makeActionButton("Approve", true, "approve");
        approve.addEventListener("click", function () {
          decide("approve", "");
        });
        actions.appendChild(approve);
      }
      var reject = makeActionButton("Reject", false, "reject");
      reject.addEventListener("click", function () {
        decide("reject", "");
      });
      actions.appendChild(reject);

      var again = makeActionButton("Re-evaluate", false, "again");
      again.addEventListener("click", function () {
        openNote(decision);
      });
      actions.appendChild(again);
      card.appendChild(actions);
    }

    needsBody.appendChild(card);
    if (busy) {
      lockCardButtons(true);
    }
    focusAfterRender();
  }

  function copyText(text, done) {
    if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
      navigator.clipboard.writeText(text).then(function () {
        done(true);
      }, function () {
        fallbackCopy(text, done);
      });
      return;
    }
    fallbackCopy(text, done);
  }

  function fallbackCopy(text, done) {
    var area = make("textarea", "clipboard-helper", text);
    area.value = text;
    area.setAttribute("readonly", "");
    document.body.appendChild(area);
    area.select();
    var ok = false;
    try {
      ok = document.execCommand("copy");
    } catch (e) {
      ok = false;
    }
    document.body.removeChild(area);
    done(ok);
  }

  function updateCountdown() {
    if (!snapshot || !snapshot.decision || !snapshot.decision.pending) {
      return;
    }
    var secondsEl = document.getElementById("pending-seconds");
    if (!secondsEl) {
      return;
    }
    var pending = snapshot.decision.pending;
    var undo = document.getElementById("undo-btn");
    if (typeof pending.until !== "number" || !isFinite(pending.until) || typeof snapshot.now !== "number" || !isFinite(snapshot.now)) {
      secondsEl.textContent = "seconds left: unknown";
      if (undo) {
        undo.disabled = true;
      }
      return;
    }
    var elapsed = (Date.now() - fetchedAt) / 1000;
    var serverNow = snapshot.now + elapsed;
    var remaining = Math.ceil(pending.until - serverNow);
    if (remaining < 0) {
      remaining = 0;
    }
    secondsEl.textContent = remaining + (remaining === 1 ? " second left" : " seconds left");
    if (undo) {
      undo.disabled = busy || remaining <= 0;
    }
  }

  function renderProjects() {
    var openSlug = snapshot.decision ? snapshot.decision.slug : null;
    var data = (Array.isArray(snapshot.projects) ? snapshot.projects : []).filter(function (p) {
      return !openSlug || p.slug !== openSlug;
    });
    var sig = JSON.stringify({ now: snapshot.now, projects: data });
    if (sig === sectionSigs.projects) {
      return;
    }
    sectionSigs.projects = sig;
    var rows = data.map(function (project) {
      var moved = numberOrUnknown(project.moved_at);
      var now = numberOrUnknown(snapshot.now);
      var movedText = moved !== null && now !== null ? relativeAge(now - moved) : "Not measured yet";
      var costText = formatProjectCost(project.usd, project.limit_usd);
      var what = textOrUnknown(project.what) + " · last moved " + movedText + " · " + costText;
      return {
        name: project.title,
        what: what,
        level: project.level,
        stage: textOrUnknown(project.step)
      };
    });
    appendRows(projectsEl, rows, "Nothing else is moving right now.");
  }

  function renderUpkeep() {
    var engine = snapshot.engine || {};
    var upkeep = snapshot.upkeep || {};
    var lines = Array.isArray(upkeep.lines) ? upkeep.lines : [];
    var lastAt = numberOrUnknown(upkeep.last_at);
    var now = numberOrUnknown(snapshot.now);
    var sig = JSON.stringify({ now: snapshot.now, engine: engine, upkeep: upkeep });
    if (sig === sectionSigs.upkeep) {
      return;
    }
    sectionSigs.upkeep = sig;

    var rows = [];
    var builder = engine.builder;
    var builderWhat;
    var builderLevel;
    var builderStage;
    if (builder === "ok") {
      builderWhat = "Answering";
      builderLevel = "ok";
      builderStage = "Fine";
    } else if (builder === "unreachable") {
      builderWhat = "Did not answer";
      builderLevel = "bad";
      builderStage = "Broken";
    } else {
      builderWhat = "Not measured yet";
      builderLevel = "idle";
      builderStage = "Not checked";
    }
    var builderAt = numberOrUnknown(engine.builder_at);
    if (builderAt !== null && now !== null) {
      builderWhat += " · last answered " + relativeAge(now - builderAt);
    }
    rows.push({
      name: "Laptop and servers",
      what: builderWhat,
      level: builderLevel,
      stage: builderStage
    });

    if (engine.paused === true) {
      var sinceText = numberOrUnknown(engine.paused_since) !== null && now !== null
        ? "Paused by Hermes " + relativeAge(now - engine.paused_since) + ". Nothing new starts until it is resumed."
        : "Paused by Hermes";
      rows.push({ name: "Factory", what: sinceText, level: "warn", stage: "Paused" });
    }

    appendRows(upkeepEl, rows, "Not measured yet");

    if (lines.length) {
      var warnCount = lines.filter(function (l) {
        return l.level === "warn" || l.level === "bad";
      }).length;
      var summaryWord = warnCount === 0
        ? "Fine"
        : warnCount + (warnCount === 1 ? " thing to know" : " things to know");
      var details = make("details", "upkeep-fold");
      // This part is redrawn often; what she opened stays open.
      details.open = upkeepOpen;
      details.addEventListener("toggle", function () {
        upkeepOpen = details.open;
      });
      details.appendChild(make("summary", "", "Health and safety — " + summaryWord));
      lines.forEach(function (line) {
        details.appendChild(makeRow(line.name, line.text, line.level, levelWord(line.level)));
      });
      upkeepEl.appendChild(details);
    }
  }

  function renderUsage() {
    var usage = snapshot.usage || null;
    var sig = JSON.stringify(usage);
    if (sig === sectionSigs.usage) {
      return;
    }
    sectionSigs.usage = sig;

    var thisWeek = usage ? numberOrUnknown(usage.this_week_usd) : null;
    var lastWeek = usage ? numberOrUnknown(usage.last_week_usd) : null;
    var factoryWeek = usage ? numberOrUnknown(usage.factory_week_usd) : null;

    if (thisWeek === null && lastWeek === null && factoryWeek === null) {
      appendRows(usageEl, [], "Not measured yet");
      return;
    }

    var thisText = thisWeek === null ? "Not measured yet" : formatUsd(thisWeek) + " this week";
    var what = "Last week: " + (lastWeek === null ? "Not measured yet" : formatUsd(lastWeek)) +
      ". Factory: " + (factoryWeek === null ? "Not measured yet" : formatUsd(factoryWeek)) +
      " this week. List price, not your bill.";

    var stageText = "unknown";
    var stageLevel = "idle";
    if (thisWeek !== null && lastWeek !== null) {
      if (thisWeek < lastWeek) {
        stageText = "Lower";
        stageLevel = "ok";
      } else if (thisWeek > lastWeek) {
        stageText = "Higher";
        stageLevel = "warn";
      } else {
        stageText = "Same";
        stageLevel = "idle";
      }
    }

    appendRows(usageEl, [{
      name: thisText,
      what: what,
      level: stageLevel,
      stage: stageText
    }], "unknown");
  }

  function renderDone() {
    var data = Array.isArray(snapshot.done) ? snapshot.done.slice(0, 5) : [];
    var sig = JSON.stringify({ now: snapshot.now, done: data });
    if (sig === sectionSigs.done) {
      return;
    }
    sectionSigs.done = sig;
    var now = numberOrUnknown(snapshot.now);

    var rows = data.map(function (item) {
      var how = item.how === "finished" ? "Finished" : item.how === "rejected" ? "Stopped" : textOrUnknown(item.how);
      var at = numberOrUnknown(item.at);
      var ageText = at !== null && now !== null ? relativeAge(now - at) : "Not measured yet";
      var whatText = how + " " + ageText;
      if (item.sales_on === true) {
        var sc = item.sales || null;
        if (sc) {
          whatText += " · Sales: " + sc.found + " found, " + sc.emailed + " sent, " +
            sc.replied + " replies, " + sc.meeting + " meetings, " +
            sc.pending + " waiting for you" +
            (typeof item.sales_at === "number" && now !== null ? " (" + relativeAge(now - item.sales_at) + ")" : "");
        } else {
          whatText += " · Sales: Not measured yet";
        }
      }
      return {
        name: item.title,
        what: whatText,
        level: item.how === "finished" ? "ok" : "idle",
        stage: how
      };
    });
    appendRows(doneEl, rows, "Nothing finished yet.");
  }

  function renderApps() {
    var data = Array.isArray(snapshot.apps) ? snapshot.apps : [];
    var sig = JSON.stringify(data);
    if (sig === sectionSigs.apps) {
      return;
    }
    sectionSigs.apps = sig;
    if (ideaAppSelect) {
      var prev = ideaAppSelect.value;
      clear(ideaAppSelect);
      var defOpt = make("option", "", "Something new");
      defOpt.value = "";
      ideaAppSelect.appendChild(defOpt);
      data.forEach(function (item) {
        var opt = make("option", "", item.name);
        opt.value = item.name;
        ideaAppSelect.appendChild(opt);
      });
      ideaAppSelect.value = prev;
      if (ideaAppSelect.value !== prev) {
        ideaAppSelect.value = "";
      }
    }
    if (!appsSection || !appsEl) {
      return;
    }
    if (!data.length) {
      appsSection.hidden = true;
      clear(appsEl);
      return;
    }
    appsSection.hidden = false;
    var rows = data.map(function (item) {
      return {
        name: item.name,
        what: item.path,
        level: "ok",
        stage: "Connected"
      };
    });
    appendRows(appsEl, rows, "unknown");
  }

  function renderPaused() {
    var data = Array.isArray(snapshot.paused_earlier) ? snapshot.paused_earlier : [];
    var sig = JSON.stringify(data);
    if (sig === sectionSigs.paused) {
      return;
    }
    sectionSigs.paused = sig;
    if (!data.length) {
      pausedSection.hidden = true;
      clear(pausedEl);
      return;
    }
    pausedSection.hidden = false;
    var rows = data.map(function (item) {
      return {
        name: item.title,
        what: item.board,
        level: "idle",
        stage: "Paused"
      };
    });
    appendRows(pausedEl, rows, "unknown");
  }

  function renderAll() {
    if (!snapshot) {
      return;
    }
    updateSummaryAndFreshness();
    renderDecision(false);
    applyRecordError();
    renderMore();
    renderProjects();
    renderUpkeep();
    renderUsage();
    renderApps();
    renderDone();
    renderPaused();
    updateCountdown();
  }

  function refreshState() {
    if (refreshPromise) {
      return refreshPromise;
    }
    refreshPromise = fetch("/api/state", {
      cache: "no-store",
      credentials: "same-origin"
    }).then(function (response) {
      if (!response.ok) {
        throw new Error("state request failed");
      }
      return response.json();
    }).then(function (data) {
      var damaged = data && data.ok === false && data.engine &&
        typeof data.engine.error === "string" && data.engine.error !== "";
      if (!data || (data.ok !== true && !damaged)) {
        throw new Error("state response was not ok");
      }
      snapshot = data;
      token = typeof data.token === "string" ? data.token : "";
      fetchedAt = Date.now();
      showOffline(false);
      renderAll();
      return true;
    }).catch(function () {
      showOffline(true);
      if (!snapshot) {
        summaryEl.textContent = "";
      }
      return false;
    }).then(function (ok) {
      refreshPromise = null;
      return ok;
    });
    return refreshPromise;
  }

  function postJson(path, payload) {
    return fetch(path, {
      method: "POST",
      cache: "no-store",
      credentials: "same-origin",
      headers: {
        "Content-Type": "application/json"
      },
      body: JSON.stringify(payload)
    }).then(function (response) {
      return response.text().then(function (text) {
        var data = null;
        try {
          data = JSON.parse(text);
        } catch (e) {
          data = null;
        }
        return { status: response.status, data: data };
      });
    }).catch(function () {
      return { status: 0, data: null };
    });
  }

  function lockCardButtons(disabled) {
    var buttons = needsBody.querySelectorAll("button");
    for (var i = 0; i < buttons.length; i++) {
      buttons[i].disabled = disabled;
    }
  }

  function setBusy(value) {
    busy = value;
    startBtn.disabled = value;
    lockCardButtons(value);
    if (!value) {
      updateCountdown();
    }
  }

  function quietReload() {
    setDecisionStatus(CODE_TEXT.reload, decisionSig);
    window.setTimeout(function () {
      window.location.reload();
    }, 250);
  }

  function decide(choice, note) {
    if (busy || !snapshot || !snapshot.decision) {
      return;
    }
    if (!token) {
      showOffline(true);
      setDecisionStatus("The factory is not running. Open it again from your apps menu.", decisionSig);
      return;
    }
    var decision = snapshot.decision;
    var payload = {
      card: decision.id,
      choice: choice,
      seen: decision.seen,
      note: note || "",
      token: token
    };
    setDecisionStatus("", null);
    setBusy(true);

    postJson("/api/decide", payload).then(function (response) {
      var data = response.data || {};
      if (response.status === 0) {
        showOffline(true);
        setBusy(false);
        setDecisionStatus("The factory is not running. Open it again from your apps menu.", decisionSig);
        return;
      }
      if (data.ok === true) {
        noteOpenFor = null;
        noteText = "";
        if (choice === "undo") {
          decisionFocusPending = "question";
        } else {
          decisionFocusPending = "result";
        }
        return refreshState().then(function () {
          setBusy(false);
        });
      }

      var code = typeof data.code === "string" ? data.code : "";
      if (code === "reload") {
        setBusy(false);
        quietReload();
        return;
      }

      var message = plainForCode(code, data.msg);
      if (code === "changed") {
        noteOpenFor = null;
        noteText = "";
        decisionSig = null;
      }
      return refreshState().then(function () {
        setBusy(false);
        setDecisionStatus(message, decisionSig);
      });
    });
  }

  function submitIdea(event) {
    event.preventDefault();
    if (busy || recordErrorMessage() !== "") {
      return;
    }
    var text = ideaInput.value.trim();
    if (!text) {
      setStatus(ideaStatus, "Write your idea first.");
      ideaInput.focus();
      return;
    }
    if (!token) {
      showOffline(true);
      setStatus(ideaStatus, "The factory is not running. Open it again from your apps menu.");
      return;
    }
    setStatus(ideaStatus, "");
    setBusy(true);

    postJson("/api/new", {
      text: text,
      experiment: quickInput.checked,
      app: ideaAppSelect && ideaAppSelect.value ? ideaAppSelect.value : null,
      token: token
    }).then(function (response) {
      var data = response.data || {};
      if (response.status === 0) {
        showOffline(true);
        setBusy(false);
        setStatus(ideaStatus, "The factory is not running. Open it again from your apps menu.");
        return;
      }
      if (data.ok === true) {
        ideaInput.value = "";
        quickInput.checked = false;
        setStatus(ideaStatus, "Started. It will appear below.");
        return refreshState().then(function () {
          setBusy(false);
        });
      }

      var code = typeof data.code === "string" ? data.code : "";
      if (code === "reload") {
        setBusy(false);
        setStatus(ideaStatus, CODE_TEXT.reload);
        window.setTimeout(function () {
          window.location.reload();
        }, 250);
        return;
      }
      setBusy(false);
      setStatus(ideaStatus, plainForCode(code, data.msg));
    });
  }

  ideaForm.addEventListener("submit", submitIdea);

  refreshState();
  window.setInterval(refreshState, 10000);
  window.setInterval(updateCountdown, 1000);
})();
