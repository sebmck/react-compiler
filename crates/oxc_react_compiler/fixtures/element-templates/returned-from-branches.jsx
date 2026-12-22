// @enableElementTemplates
function Status({ kind, text }) {
  if (kind === "error") {
    return (
      <p className="error">
        <b>{text}</b>
      </p>
    );
  }
  const ok = (
    <p className="ok">
      <i>{text}</i>
    </p>
  );
  return kind === "none" ? null : kind === "loading" ? (
    <p>
      <u>Loading</u>
    </p>
  ) : (
    ok
  );
}

export const FIXTURE_ENTRYPOINT = {
  fn: Status,
  params: [{ kind: "ok", text: "Done" }],
  sequentialRenders: [
    { kind: "ok", text: "Done" },
    { kind: "error", text: "Failed" },
    { kind: "error", text: "Failed again" },
    { kind: "loading", text: "" },
    { kind: "none", text: "" },
  ],
};
