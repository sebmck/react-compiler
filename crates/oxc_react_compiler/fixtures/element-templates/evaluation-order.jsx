// @enableElementTemplates
function log(value) {
  console.log(value);
  return value;
}

function KeyFirst({ name }) {
  return (
    <p key={log("first key")} title={log("title")}>
      {log("before")}
      <b title={log("nested")}>{log(name)}</b>
      {log("after")}
    </p>
  );
}

// The key of a template is evaluated first, so this isn't one.
function KeyLast({ name }) {
  return (
    <p title={log("title")} key={log("second key")}>
      <b>{log(name)}</b>
    </p>
  );
}

function Component({ name }) {
  return [KeyFirst({ name }), KeyLast({ name })];
}

export const FIXTURE_ENTRYPOINT = {
  fn: Component,
  params: [{ name: "a" }],
};
