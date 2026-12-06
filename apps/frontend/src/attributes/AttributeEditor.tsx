import {createPortal} from "react-dom";
import "./attribute-editor.css";
import {useState, type ReactNode} from "react";
import {Modal} from "../studio-ui";
import {AttributeInput} from "./AttributeInput";

export function AttributeEditAction({open, disabledReason}: {open?: () => void; disabledReason?: string}) {
  return <button type="button" disabled={!open} title={!open ? disabledReason ?? "Chọn một đối tượng trên trang để sửa thuộc tính." : undefined} onClick={open}>Sửa thuộc tính</button>;
}

export function AttributeEditorDialog({layerName, featureId, dirty, closeBlocked, saveDisabled, retry, close, save, json, children}: {
  layerName: string;
  featureId: string;
  dirty: boolean;
  closeBlocked: boolean;
  saveDisabled: boolean;
  retry?: boolean;
  json?: string;
  close: () => void;
  save: () => void;
  children: ReactNode;
}) {
  const [confirmDiscard, setConfirmDiscard] = useState(false);
  function requestClose() {
    if (closeBlocked) return;
    if (dirty) setConfirmDiscard(true);
    else close();
  }
  return createPortal(<div className="ovg-feature-dialog"><Modal id="gis.feature-form" surface="modeless" title="Sửa biểu mẫu đối tượng" close={requestClose} closeOnBackdrop={false}
    footer={confirmDiscard ? <>
      <span role="status">Bỏ thay đổi chưa lưu?</span>
      <button type="button" onClick={() => setConfirmDiscard(false)} autoFocus>Tiếp tục sửa</button>
      <button type="button" disabled={closeBlocked} onClick={close}>Bỏ thay đổi</button>
    </> : <button type="button" className="primary" disabled={saveDisabled} onClick={save}>{retry ? "Thử lại lưu" : "Lưu toàn bộ thuộc tính"}</button>}>
    <p>{layerName} · ID đối tượng {featureId}</p>
    {children}
    {json!==undefined&&<details className="ovg-json-preview"><summary>Thuộc tính dạng JSON</summary><textarea rows={4} aria-label={"Thuộc tính "+featureId} value={json} readOnly/></details>}
  </Modal></div>, document.body);
}

interface FieldProps {
  id: string;
  name: string;
  label?: string;
  type: string;
  raw: string;
  nullable: boolean;
  nil: boolean;
  multiline?: boolean;
  maxLength?: number;
  hint?: string;
  error?: string;
  choices?: ReactNode;
  children?: ReactNode;
  change: (raw: string) => void;
  setNull: (nil: boolean) => void;
}

export function AttributeFieldControl({id, name, label = name, type, raw, nullable, nil, multiline, maxLength, hint, error, choices, children, change, setNull}: FieldProps) {
  const description = [hint && id+"-hint", error && id+"-error"].filter(Boolean).join(" ");
  return <div className="ovg-form-field">
    <label htmlFor={id}>{label}{nullable ? "" : " *"}</label>
    <AttributeInput id={id} name={label} type={type} value={raw} disabled={nil} required={!nullable}
      invalid={!!error} describedBy={description || undefined} multiline={multiline} maxLength={maxLength} onChange={change}/>
    {choices}
    {nullable && <label><input type="checkbox" aria-label={"NULL "+name} checked={nil} onChange={event => setNull(event.target.checked)}/> NULL</label>}
    {hint && <small id={id+"-hint"}>{hint}</small>}
    {error && <small id={id+"-error"} className="error" role="alert">{error}</small>}
    {children}
  </div>;
}
