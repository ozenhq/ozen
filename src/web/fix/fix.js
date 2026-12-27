  // "Fix the text": a line's text button opens the dialog. This is a fragment of page.html's script (it uses its
  // `$`, `api`, `refresh`, `say`, `shown` and `ERRORS`), placed where the page's script marker is. Text is set with
  // value and textContent only. The block keeps its names apart from tag.js.
  {
    const fixDlg = $('fix');
    const fixText = $('fix-text');
    const fixForm = $('fix-form');
    let current = null; // the line id the dialog is for
    let opened = 0; // counts the opens: a reply for an earlier open must not touch this one

    const note = (text, failed) => {
      $('fix-state').textContent = text;
      $('fix-state').classList.toggle('err', !!failed);
      $('fix-face').hidden = !failed;
      if (text) $('fix-state').scrollIntoView({ block: 'nearest' });
    };

    // The fieldset holds every control that a save turns off.
    const busy = (on) => { $('fix-body').disabled = on; };

    // The line's text button, found again by line id: the list redraws after a save.
    const back = (id) => {
      const b = shown.get(id)?.querySelector('.text');
      if (b) b.focus();
    };

    const here = (open) => open === opened && fixDlg.open;

    // POST /api/fix answers 200, or an error status and the reason as text. On success the dialog closes; on failure it
    // stays open with the reason, or, when it closed meanwhile, the reason goes to the page's message.
    const save = async (ev) => {
      ev.preventDefault();
      const id = current;
      const open = opened;
      busy(true);
      note('Saving the text…');
      let err = '';
      try {
        const r = await api('/api/fix', 'POST', { id, text: fixText.value.replace(/\n/g, ' ') });
        if (r.ok) { if (here(open)) fixDlg.close(); }
        else {
          err = (await r.text()) || ERRORS.fix; // the server's own reason wins
          console.error('POST /api/fix', r.status, err);
        }
      } catch (e) {
        console.error('POST /api/fix', e);
        err = ERRORS.net;
      }
      if (open === opened) busy(false); // a late reply must not re-enable a newer save
      await refresh();
      if (err && here(open)) { note(err, true); fixText.focus({ preventScroll: true }); }
      else if (err) say(err, true);
      // only when the focus was lost with the redrawn line: a late reply must not take it from elsewhere
      if (!fixDlg.open && document.activeElement === document.body) back(id);
    };

    const openFix = (button) => {
      current = button.closest('li').dataset.id;
      opened++;
      busy(false);
      fixText.value = button.textContent;
      fixText.dir = button.parentElement.dir;
      note('');
      fixDlg.showModal();
      fixText.focus();
    };

    $('lines').addEventListener('click', (e) => {
      const b = e.target.closest('.text');
      if (b) openFix(b);
    });
    // Enter saves; Shift+Enter is a line break, which the save turns into a space
    fixText.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
        e.preventDefault();
        fixForm.requestSubmit();
      }
    });
    fixForm.addEventListener('submit', save);
    $('fix-close').addEventListener('click', () => fixDlg.close());
    fixDlg.addEventListener('close', () => back(current));
  }
