// @enableElementTemplates
function Card({ title, count, name, note }) {
  const label = "card";
  return (
    <div className={label} data-count={count} hidden={false}>
      Hello {name}, {null}
      {""}
      {3}
      <p>
        <b>
          a &lt; b {"{"} {title}
        </b>
        <i title="static">{note}</i>
        <br />
      </p>
      <p title={title} style={{ color: "red" }}>
        {"line\nbreak"}
      </p>
      {count}
    </div>
  );
}

const first = { title: "Title", count: 1, name: "Sam", note: "x" };

export const FIXTURE_ENTRYPOINT = {
  fn: Card,
  params: [first],
  sequentialRenders: [
    first,
    { ...first, count: 2 },
    { ...first, name: undefined, note: ["a", <u key="u">b</u>] },
    { ...first, title: 0 },
  ],
};
