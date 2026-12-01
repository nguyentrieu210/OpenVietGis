type Props = {
  id: string;
  name: string;
  type: string;
  value: string;
  disabled: boolean;
  multiline?: boolean;
  maxLength?: number;
  required?: boolean;
  invalid?: boolean;
  describedBy?: string;
  onChange: (raw: string) => void;
};

export function AttributeInput({id,name,type,value,disabled,multiline,maxLength,required,invalid,describedBy,onChange}:Props) {
  const props={id,"aria-label":name,"aria-required":required,"aria-invalid":invalid,"aria-describedby":describedBy,disabled,value};
  if(type==="boolean")return <select {...props} onChange={e=>onChange(e.target.value)}>
    <option value="">Chọn</option><option value="true">Đúng</option><option value="false">Sai</option>
  </select>;
  if(multiline)return <textarea {...props} rows={3} maxLength={maxLength} onChange={e=>onChange(e.target.value)}/>;
  return <input {...props} maxLength={maxLength}
    inputMode={type==="integer"?"numeric":type==="decimal"||type==="number"?"decimal":"text"}
    placeholder={type==="timestamp"?"2026-01-01T00:00:00Z":type} onChange={e=>onChange(e.target.value)}/>;
}
