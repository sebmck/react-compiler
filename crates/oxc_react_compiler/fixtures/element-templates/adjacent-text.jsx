// @enableElementTemplates
// Each string is a text node of its own, so they can't be printed as one text.
function Component({ name }) {
  return (
    <p>
      {"one"}two{" three "}
      <b>
        {"a"}b{name}
      </b>
      {name}
    </p>
  );
}

export const FIXTURE_ENTRYPOINT = {
  fn: Component,
  params: [{ name: "x" }],
  sequentialRenders: [{ name: "x" }, { name: "y" }],
};
