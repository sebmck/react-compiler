// @enableElementTemplates
import { jsx } from "react/jsx-runtime";

const createTemplate = (v) => v;
const _template = "taken";

function Component({ v, k }) {
  return (
    <p title={_template}>
      <b>{createTemplate(v)}</b>
      {k}
    </p>
  );
}

function Manual() {
  return jsx("i", { children: "manual" });
}

export const FIXTURE_ENTRYPOINT = {
  fn: ({ v }) => (
    <>
      <Component v={v} k="k" />
      <Manual />
    </>
  ),
  params: [{ v: "a" }],
  sequentialRenders: [{ v: "a" }, { v: "b" }],
};
