// @enableElementTemplates @outputMode:"ssr"
function Row({ name, id, onPick }) {
  return (
    <li title={id} onClick={() => onPick(id)}>
      <b>{name}</b>
    </li>
  );
}

export const FIXTURE_ENTRYPOINT = {
  fn: Row,
  params: [{ name: "One", id: "1", onPick() {} }],
};
