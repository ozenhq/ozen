  // "Who said this?": a speaker button opens the dialog. This is a fragment of page.html's script (it uses its
  // `$`, `api`, `refresh`, `say`, `shown`, `readReply` and `ERRORS`), placed where the page's script marker is. Text is set with textContent only.
  const dlg = $('tag');
  let current = null; // the line id the dialog is for
  let loading = null; // the line id whose clip is being fetched
  let audioUrl = null; // blob: URL of the clip being played; revoked when replaced or closed
  let review = []; // the Review ids of the last state, most uncertain first (show() sets them)
  let fromReview = false; // Review opened the dialog: after a tag, focus goes back to it for the next line

  // "Review N": how many unsure lines still wait. Review has no lines to ask about: disabled.
  const reviewButton = () => {
    $('review').textContent = review.length ? 'Review ' + review.length : 'Review';
    $('review').disabled = review.length === 0;
  };

  const note = (text, failed) => {
    $('tag-state').textContent = text;
    $('tag-state').classList.toggle('err', !!failed);
    $('tag-face').hidden = !failed;
    if (text) $('tag-state').scrollIntoView({ block: 'nearest' });
  };

  // The name form's own error, shown next to its field.
  const nameNote = (text) => {
    $('tag-name-note').textContent = text;
    $('tag-name-note').hidden = !text;
  };

  // A reply belongs to the dialog only while it is open for the line the request was for.
  const here = (id) => current === id && dlg.open;

  // Logs a non-OK reply with its route and status. Returns the reply's text (ERRORS.refused when empty), or null when OK.
  const refused = async (r, route) => {
    if (r.ok) return null;
    const text = await r.text();
    console.error(route, r.status, text);
    return text || ERRORS.refused;
  };

  const stopAudio = () => {
    const a = $('tag-audio');
    a.pause();
    a.removeAttribute('src');
    a.load();
    a.hidden = true;
    if (audioUrl) URL.revokeObjectURL(audioUrl);
    audioUrl = null;
  };

  // The fieldset holds every control that a save turns off.
  const busy = (on) => { $('tag-body').disabled = on; };

  // The line's speaker button, found again by line id: the list redraws after a tag.
  const back = (id) => {
    const b = shown.get(id)?.querySelector('.speaker');
    if (b) b.focus();
  };

  const play = async (id) => {
    if (loading === id) return; // two cuts of one clip would write the same file
    loading = id;
    note('Loading the line…');
    try {
      let text = null, blob = null;
      try {
        const r = await api('/api/clip?id=' + encodeURIComponent(id));
        text = await refused(r, 'GET /api/clip');
        if (text === null) blob = await r.blob();
      } catch (e) {
        console.error('GET /api/clip', e);
        if (here(id)) note(ERRORS.net, true);
        return;
      }
      if (!here(id)) return;
      if (text !== null) return note(text, true);
      try {
        stopAudio();
        audioUrl = URL.createObjectURL(blob);
        const a = $('tag-audio');
        a.src = audioUrl;
        a.hidden = false;
        a.play().catch((e) => {
          if (e.name === 'AbortError') return; // a stop or a newer clip interrupted it: not a failure
          if (e.name === 'NotSupportedError') return; // the audio element's error event shows the load text
          console.error('audio play', e);
          if (here(id)) note(ERRORS.audioPlay, true);
        });
        note('');
      } catch (e) {
        console.error('audio setup', e);
        note(ERRORS.audioLoad, true);
      }
    } finally {
      if (loading === id) loading = null;
    }
  };

  // POST /api/tag answers {ok, message}. On success the dialog closes; on failure it stays open with the reason,
  // or, when it closed meanwhile, the reason goes to the page's message.
  const save = async (body) => {
    const id = current;
    const focused = document.activeElement;
    busy(true);
    note('Saving the tag…');
    let err = '', unread = false;
    const queued = fromReview;
    try {
      const r = await api('/api/tag', 'POST', body);
      const text = await r.text();
      const j = readReply(r, text);
      unread = j.unread;
      if (r.ok && j.ok === true) { if (here(id)) dlg.close(); }
      else {
        console.error('POST /api/tag', r.status, text);
        err = unread ? ERRORS.tagReply : j.message || ERRORS.tag;
      }
    } catch (e) {
      console.error('POST /api/tag', e);
      err = ERRORS.net;
    }
    busy(false);
    await refresh();
    if (err && here(id)) { note(err, true); focused?.focus({ preventScroll: true }); }
    else if (err) say(err, true, unread);
    if (!dlg.open) (queued && !err && !$('review').disabled ? $('review').focus({ preventScroll: true }) : back(id));
  };

  // The name form opens directly under the "New person…" entry that was chosen.
  const showNew = (entry) => {
    entry.after($('tag-new'));
    $('tag-new').hidden = false;
    nameNote('');
    $('tag-name').focus();
    $('tag-new').querySelector('button[type="submit"]').scrollIntoView({ block: 'nearest' });
  };

  // The menu's entries are the server's (`ozen tag-menu`). "Ignore all" lists several lines; "Ignore this voice" one.
  const choose = (e, id, entry) => {
    if (e.action === 'play') return play(id);
    if (e.action === 'new') return showNew(entry);
    if (e.action === 'tag') return save({ id, name: e.arg });
    const all = e.arg.length > 1;
    if (all && !window.confirm(e.title + '? Ignored voices are not transcribed from now on.')) return;
    return save({ ignore: id, all });
  };

  const showMenu = (list, id) => {
    $('tag-menu').replaceChildren(...list.map((e) => {
      if (e.action === 'separator') return document.createElement('hr');
      const b = document.createElement('button');
      b.type = 'button';
      b.textContent = e.title;
      b.addEventListener('click', () => choose(e, id, b));
      return b;
    }));
    // said right under the ignore entries, not somewhere else in the dialog
    const last = list.map((e) => e.action).lastIndexOf('ignore');
    if (last < 0) return;
    const p = document.createElement('p');
    p.className = 'muted';
    p.textContent = 'Ignored voices are not transcribed from now on.';
    $('tag-menu').children[last].after(p);
  };

  const open = async (id) => {
    current = id;
    busy(false);
    $('tag-line').textContent = shown.get(id).querySelector('p').textContent;
    $('tag-body').append($('tag-new')); // the form may sit inside the menu that is about to be emptied
    $('tag-menu').replaceChildren();
    $('tag-new').hidden = true;
    $('tag-name').value = '';
    nameNote('');
    note('Loading the choices…');
    dlg.showModal();
    let text = null, body = null;
    try {
      const r = await api('/api/menu?id=' + encodeURIComponent(id));
      text = await refused(r, 'GET /api/menu');
      if (text === null) body = await r.text();
    } catch (e) {
      console.error('GET /api/menu', e);
      if (here(id)) note(ERRORS.net, true);
      return;
    }
    if (!here(id)) return;
    if (text !== null) return note(text, true);
    let list;
    try { list = JSON.parse(body); } catch (e) {
      console.error('GET /api/menu', e);
      return note(ERRORS.tagParse, true);
    }
    try { showMenu(list, id); } catch (e) {
      console.error('menu', e);
      return note(ERRORS.tagRender, true);
    }
    note('');
    $('tag-menu').querySelector('button')?.focus();
  };

  $('lines').addEventListener('click', (e) => {
    const b = e.target.closest('.speaker');
    if (!b) return;
    fromReview = false;
    open(b.closest('li').dataset.id);
  });
  // the most uncertain line: shown, then its dialog; a line that left the list is no line to open
  $('review').addEventListener('click', () => {
    const id = review[0];
    if (!shown.has(id)) return;
    shown.get(id).scrollIntoView({ block: 'start' });
    fromReview = true;
    open(id);
  });
  // a blank name is not a tag: Clear tag is the menu's own entry
  $('tag-new').addEventListener('submit', (e) => {
    e.preventDefault();
    const name = $('tag-name').value.trim();
    if (!name) return nameNote(ERRORS.nameEmpty);
    nameNote('');
    save({ id: current, name });
  });
  $('tag-close').addEventListener('click', () => dlg.close());
  $('tag-audio').addEventListener('error', (e) => {
    console.error('audio', e);
    if (dlg.open) note(ERRORS.audioLoad, true);
  });
  dlg.addEventListener('close', () => {
    stopAudio();
    back(current);
  });
