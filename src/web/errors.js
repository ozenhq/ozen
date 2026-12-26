  // The page's error texts. Each names the cause and the next step. This is a fragment of page.html's script, put first
  // so every later fragment may read ERRORS. "Terminal" means the terminal that runs `ozen app`.
  const ERRORS = {
    net: 'Ozen is not answering. Check that the terminal running `ozen app` is still open.',
    refused: 'Ozen refused the request and gave no reason. Look at the terminal running `ozen app`.',
    parse: 'Ozen sent an answer that this page cannot read. Restart `ozen app`, then press Retry.',
    render: 'The page failed to show the answer. Press Retry. If it fails again, restart `ozen app`.',
    command: 'The command failed and Ozen gave no reason. Look at the terminal running `ozen app`, then try again.',
    tag: 'The tag did not change and Ozen gave no reason. Look at the terminal running `ozen app`, then try again.',
    fix: 'The text did not change and Ozen gave no reason. Look at the terminal running `ozen app`, then try again.',
    audioPlay: 'The audio did not play. Check the volume, then press Play again.',
    audioLoad: 'The audio did not load. Press Play again. If it fails again, look at the terminal running `ozen app`.',
    nameEmpty: 'Type a name. To remove the tag, press Clear tag.',
  };
