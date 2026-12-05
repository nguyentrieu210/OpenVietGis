/** Exact-key, bounded many-to-one spreadsheet join. Blank keys never match. */
export function joinKeyOf(value:unknown):string|null{
 if(typeof value==="string")return value.trim()?value:null;
 if(typeof value==="number")return Number.isSafeInteger(value)?String(value):null;
 if(typeof value==="boolean")return String(value);
 return null;
}
export function joinLookup(rows:readonly string[][],key:number,value:number){
 if(key<0||value<0||key===value||rows.length>10000)throw Error("Chọn hai cột nguồn khác nhau; tối đa 10.000 dòng.");
 const map=new Map<string,string>();let blank=0;
 for(const row of rows){if(key>=row.length||value>=row.length)throw Error("Số cột không đồng nhất.");const k=joinKeyOf(row[key]);if(k===null){blank++;continue}if(map.has(k))throw Error("Khóa Excel trùng: "+k);map.set(k,row[value]!);}
 return {map,blank};
}
export function stripTrailingNewlines(raw:string){return raw.replace(/(?:\r?\n)+$/,"")}
/** Pasted Excel TSV or quoted CSV with a unique, non-empty header row. */
export function joinTable(raw:string){const lines=stripTrailingNewlines(raw).split(/\r?\n/);if(lines.length<2||lines.length>10001)throw Error("Dán tối thiểu 2 dòng, tối đa 10.000 dòng từ Excel");const sep=lines[0].includes("\t")?"\t":",";const parse=(s:string)=>{if(sep==="\t")return s.split("\t");const cells:string[]=[];let v="",quoted=false;for(let i=0;i<s.length;i++){const c=s[i];if(c==='"'){if(quoted&&s[i+1]==='"'){v+='"';i++}else quoted=!quoted}else if(c===","&&!quoted){cells.push(v);v=""}else v+=c}if(quoted)throw Error("CSV chứa dấu nháy không đóng; dán TSV từ Excel");cells.push(v);return cells};const header=parse(lines[0]).map(x=>x.trim());if(header.some(x=>!x)||new Set(header).size!==header.length)throw Error("Tiêu đề trống hoặc trùng");const body=lines.slice(1).map(parse);if(body.some(x=>x.length!==header.length))throw Error("Số cột không đồng nhất");return {header,body}}
