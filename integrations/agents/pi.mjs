import { desk, listen, tools, control } from "./desk.mjs";

export default function edgeforager(pi) {
  registerPi(pi, process.env, desk);
}

export function registerPi(pi, env, openDesk) {
  const session = (ctx) =>
    openDesk(
      env.EDGEFORAGER_BIN,
      env.EDGEFORAGER_HOME,
      "pi",
      ctx.sessionManager.getSessionId(),
    );
  let close;
  pi.on("session_start", async (_event, ctx) => {
    close?.();
    const id = ctx.sessionManager.getSessionId();
    let warned = false;
    close = listen(
      session(ctx),
      (content, eventId) => {
        if (ctx.sessionManager.getSessionId() !== id)
          throw Error("Session changed");
        if (
          ctx.sessionManager
            .getBranch()
            .some(
              (e) =>
                e.type === "custom_message" && e.details?.eventId === eventId,
            )
        )
          return;
        pi.sendMessage({
          customType: "edgeforager-alert",
          content,
          display: true,
          details: { eventId },
        });
      },
      (e) => {
        if (!warned) ctx.ui.notify(e.message, "warning");
        warned = true;
      },
    );
  });
  pi.on("session_shutdown", async () => close?.());
  for (const t of tools(null))
    pi.registerTool({
      ...t,
      async execute(id, input, _signal, _update, ctx) {
        return tools(session(ctx))
          .find((x) => x.name === t.name)
          .execute(id, input);
      },
    });
  pi.registerCommand("ef", {
    description: "Review, check, start or pause a private EdgeForager mandate",
    async handler(args, ctx) {
      let content;
      try {
        content = await control(session(ctx), args);
      } catch (e) {
        content = e.message;
      }
      pi.sendMessage({
        customType: "edgeforager-control",
        content,
        display: true,
      });
    },
  });
}
