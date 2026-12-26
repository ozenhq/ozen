  // "Who said this?": a speaker button opens the dialog. This is a fragment of page.html's script (it uses its
  // `$`, `api`, `refresh` and `shown`), placed where the page's script marker is. Text is set with textContent only.
  const dlg = $('tag');
  let current = null; // the line id the dialog is for
  let audioUrl = null; // blob: URL of the clip being played; revoked when replaced or closed

  const note = (text, failed) => {
    $('tag-state').textContent = text;
    $('tag-state').classList.toggle('err', !!failed);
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

  // The fieldset holds every control that a save or a clip request turns off.
  const busy = (on) => { $('tag-body').disabled = on; };

  // The line's speaker button, found again by line id: the list redraws after a tag.
  const back = (id) => {
    const b = shown.get(id)?.querySelector('.speaker');
    if (b) b.focus();
  };

  const play = async (id) => {
    note('Loading the line…');
    try {
      const r = await api('/api/clip?id=' + encodeURIComponent(id));
      if (!r.ok) return note(await r.text(), true);
      stopAudio();
      audioUrl = URL.createObjectURL(await r.blob());
      const a = $('tag-audio');
      a.src = audioUrl;
      a.hidden = false;
      a.play().catch(() => {});
      note('');
    } catch (e) {
      console.error('GET /api/clip', e);
      note('Ozen is not answering', true);
    }
  };

  // POST /api/tag answers {ok, message}. On success the dialog closes; on failure it stays open with the reason.
  const save = async (body) => {
    const id = current;
    busy(true);
    note('Saving the tag…');
    try {
      const r = await api('/api/tag', 'POST', body);
      const text = await r.text();
      let j;
      try { j = JSON.parse(text); } catch { j = { ok: false, message: text }; }
      if (r.ok && j.ok === true) dlg.close();
      else note(j.message || 'The tag did not change.', true);
    } catch (e) {
      console.error('POST /api/tag', e);
      note('Ozen is not answering', true);
    } finally {
      busy(false);
      await refresh();
      if (!dlg.open) back(id);
    }
  };

  const showNew = () => {
    $('tag-new').hidden = false;
    $('tag-name').focus();
  };

  // The menu's entries are the server's (`ozen tag-menu`). "Ignore all" lists several lines; "Ignore this voice" one.
  const choose = (e, id) => {
    if (e.action === 'play') return play(id);
    if (e.action === 'new') return showNew();
    if (e.action === 'tag') return save({ id, name: e.arg });
    return save({ ignore: id, all: e.arg.length > 1 });
  };

  const showMenu = (list, id) => {
    $('tag-menu').replaceChildren(...list.map((e) => {
      if (e.action === 'separator') return document.createElement('hr');
      const b = document.createElement('button');
      b.type = 'button';
      b.textContent = e.title;
      b.addEventListener('click', () => choose(e, id));
      return b;
    }));
  };

  const open = async (id) => {
    current = id;
    $('tag-line').textContent = shown.get(id).querySelector('p').textContent;
    $('tag-menu').replaceChildren();
    $('tag-new').hidden = true;
    $('tag-name').value = '';
    note('Loading the choices…');
    dlg.showModal();
    try {
      const r = await api('/api/menu?id=' + encodeURIComponent(id));
      if (!r.ok) return note(await r.text(), true);
      showMenu(await r.json(), id);
      note('');
      $('tag-menu').querySelector('button')?.focus();
    } catch (e) {
      console.error('GET /api/menu', e);
      note('Ozen is not answering', true);
    }
  };

  $('lines').addEventListener('click', (e) => {
    const b = e.target.closest('.speaker');
    if (b) open(b.closest('li').dataset.id);
  });
  // a blank name is not a tag: Clear tag is the menu's own entry
  $('tag-new').addEventListener('submit', (e) => {
    e.preventDefault();
    const name = $('tag-name').value.trim();
    if (!name) return note('Type a name. To remove the tag, press Clear tag.', true);
    save({ id: current, name });
  });
  $('tag-close').addEventListener('click', () => dlg.close());
  dlg.addEventListener('close', () => {
    stopAudio();
    back(current);
  });
