// @enableElementTemplates
function Row({ name, id, onPick }) {
  return (
    <li className="row" title={id} onClick={() => onPick(id)}>
      <b>{name}</b>
      <i>static</i>
    </li>
  );
}

const onPick = () => {};
const first = { name: "One", id: "1", onPick };
const second = { name: "Two", id: "1", onPick };

export const FIXTURE_ENTRYPOINT = {
  fn: Row,
  params: [first],
  sequentialRenders: [first, first, second, { ...second, name: "" }, { ...second, name: null }, first],
};
