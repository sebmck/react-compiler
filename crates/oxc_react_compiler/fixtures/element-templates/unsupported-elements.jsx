// @enableElementTemplates
import { useRef } from "react";

function WithRef() {
  const ref = useRef(null);
  return <div ref={ref}><b>ref</b></div>;
}
function WithSpread({ props }) {
  return <div {...props}><b>spread</b></div>;
}
function WithInput({ value }) {
  return <div><input defaultValue={value} /></div>;
}
function WithSvg({ size }) {
  return <svg width={size}><g><path d="M0 0" /></g></svg>;
}
function WithCustomElement({ name }) {
  return <my-element><b>{name}</b></my-element>;
}
function WithComponent({ name }) {
  return <div><WithSvg size={name} /></div>;
}
function WithNestedKey({ name }) {
  return <div><b key={name}>key</b></div>;
}
function WithSpecialEvent({ onEnter }) {
  return <div onMouseEnter={onEnter}><b>event</b></div>;
}
function WithOneElement({ name }) {
  return <div>{name}</div>;
}
function WithElementAsValue({ name, isBold }) {
  return <div><i>{name}</i>{isBold ? <b>{name}</b> : null}</div>;
}
function WithDuplicateAttribute({ name }) {
  return <div title="a" title={name}><b>twice</b></div>;
}

function All({ name }) {
  return (
    <>
      <WithRef />
      <WithSpread props={{ title: name }} />
      <WithInput value={name} />
      <WithSvg size={name} />
      <WithCustomElement name={name} />
      <WithComponent name={name} />
      <WithNestedKey name={name} />
      <WithSpecialEvent onEnter={() => {}} />
      <WithOneElement name={name} />
      <WithElementAsValue name={name} isBold={name === "2"} />
      <WithDuplicateAttribute name={name} />
    </>
  );
}

export const FIXTURE_ENTRYPOINT = {
  fn: All,
  params: [{ name: "1" }],
  sequentialRenders: [{ name: "1" }, { name: "2" }, { name: "1" }],
};
