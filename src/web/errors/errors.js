  // The page's error texts and failure status words. Each text names the cause and the next step. This is a fragment of
// page.html's script, put first so every later fragment may read them.
const NO_REASON = '/*NO_REASON*/'; // from the Rust side (error.rs)
const STATUS = { offline: 'No connection', refused: 'Request refused', page: 'Page error' };
const ERRORS = {
  net: 'Ozen is not answering. Check that `ozen app` is still running. If it stopped, start it and open the new address it prints.',
  refused: 'Ozen refused the request and gave no reason: ' + NO_REASON + '.',
  parse: 'Ozen sent an answer that this page cannot read. Restart `ozen app` and open the new address it prints.',
  render: 'The page failed to show the answer. Press Retry. If it fails again, restart `ozen app` and open the new address.',
  reply: 'Ozen sent an answer that this page cannot read. Check the state shown, then try again.',
  command: 'The command failed with no reason: ' + NO_REASON + '.',
  tag: 'The tag did not change and no reason came: ' + NO_REASON + '.',
  tagReply: 'Ozen sent an answer that this page cannot read. Your change may be saved: check the line in the transcript before you try again.',
  tagParse: 'Ozen sent an answer that this page cannot read. Close this box and open the line again. If it fails again, restart `ozen app` and open the new address.',
  tagRender: 'The page failed to show the choices. Close this box and open the line again. If it fails again, restart `ozen app` and open the new address.',
  fix: 'The text did not change and no reason came: ' + NO_REASON + '.',
  audioPlay: 'The audio did not start. Press play on the audio player.',
  audioLoad: 'The audio did not load. Close this box and open the line again.',
  nameEmpty: 'Type a name. To remove the tag, press Clear tag.',
  };

  // A POST reply as {ok, message}. `unread`: a 2xx reply that is not that object, such as text or `null`; a refused
  // reply keeps the server's text.
  const readReply = (r, text) => {
    try {
      const j = JSON.parse(text);
      if (typeof j?.ok === 'boolean') return j;
    } catch { /* not JSON: the line below answers */ }
    return { ok: false, unread: r.ok, message: r.ok ? ERRORS.reply : text };
  };
