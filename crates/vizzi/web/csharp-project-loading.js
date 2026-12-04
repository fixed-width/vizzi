export function installCSharpProjectLoading(dialog, menu, {read, save, failed}) {
  let decision, pending;
  async function updateDecision(signal) {
    const status = await read(signal);
    signal?.throwIfAborted();
    decision = status;
    menu.hidden = decision === null;
  }
  const ready = updateDecision().catch(() => {});

  async function promptUser(prompt) {
    const {signal} = prompt.controller;
    await updateDecision(signal);
    if (decision === null || (!prompt.fromMenu && decision !== 'undecided')) return;
    dialog.returnValue = '';
    const closed = new Promise(resolve => dialog.addEventListener('close', resolve, {once: true}));
    const close = () => dialog.close();
    dialog.showModal();
    signal.addEventListener('abort', close, {once: true});
    try {
      await closed;
    } finally {
      signal.removeEventListener('abort', close);
    }
    signal.throwIfAborted();
    if (dialog.returnValue) decision = await save(dialog.returnValue === 'allow', signal);
  }

  async function ask(fromMenu, signal) {
    if (pending?.controller.signal.aborted) await pending.done;
    signal?.throwIfAborted();
    if (!pending) {
      const prompt = {controller: new AbortController(), fromMenu, lookups: 0};
      pending = prompt;
      prompt.done = promptUser(prompt).catch(error => {
        if (!prompt.controller.signal.aborted) failed(error);
      }).finally(() => { pending = undefined; });
    }
    const prompt = pending;
    if (fromMenu) prompt.fromMenu = true;
    else prompt.lookups++;
    const cancel = () => {
      prompt.lookups--;
      if (prompt.lookups === 0 && !prompt.fromMenu) prompt.controller.abort();
    };
    signal?.addEventListener('abort', cancel, {once: true});
    try {
      await prompt.done;
    } finally {
      signal?.removeEventListener('abort', cancel);
    }
  }

  menu.onclick = () => {
    menu.closest('details').open = false;
    void ask(true);
  };

  return async (symbol, signal) => {
    const language = symbol.language ?? (symbol.source.path.toLowerCase().endsWith('.cs') ? 'csharp' : null);
    if (language !== 'csharp') return null;
    await ready;
    signal?.throwIfAborted();
    if (decision !== null) await ask(false, signal);
    signal?.throwIfAborted();
    return decision == null ? null : decision === 'trusted';
  };
}
