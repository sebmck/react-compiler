// @enableElementTemplates
function Component({ name }) {
  const element = (
    <p title={name}>
      <b>{name}</b>
    </p>
  );
  // The props of a template aren't what's in the JSX.
  console.log(element.props.title);
  return element;
}

export const FIXTURE_ENTRYPOINT = {
  fn: Component,
  params: [{ name: "a" }],
  sequentialRenders: [{ name: "a" }, { name: "b" }],
};
