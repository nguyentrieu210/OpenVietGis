type Props = {
  id: string;
  name: string;
  type: string;
  value: string;
  disabled: boolean;
  multiline?: boolean;
  maxLength?: number;
  onChange: (raw: string) => void;
};

export function AttributeInput({id,name,type,value,disabled,multiline,maxLength,onChange}:Props) {
  const props={id,"aria-label":name,disabled,value};
  if(type==="boolean")return <select {...props} onChange={e=>onChange(e.target.value)}>
    <option value="">Chọn</option><option value="true">true</option><option value="false">false</option>
  </select>;
  if(multiline)return <textarea {...props} rows={3} maxLength={maxLength} onChange={e=>onChange(e.target.value)}/>;
  return <input {...props} maxLength={maxLength}
    inputMode={type==="integer"?"numeric":type==="decimal"||type==="number"?"decimal":"text"}
    placeholder={type==="timestamp"?"2026-01-01T00:00:00Z":type} onChange={e=>onChange(e.target.value)}/>;
}
