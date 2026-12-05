import {describe,it,expect} from 'vitest';
import {validateDrawing,snapLocalPoint,hasUnsavedFields,previewGeometry} from '@openvietgis/spatial-workspace/edit-session';
const project=(p:[number,number]):[number,number]=>[p[0]*100,p[1]*100];
const unproject=(p:[number,number]):[number,number]=>[p[0]/100,p[1]/100];
const f:GeoJSON.Feature={type:'Feature',id:'a',geometry:{type:'LineString',coordinates:[[0,0],[2,0]]},properties:{}};
describe('native editing shares Web preflight and snapping math',()=>{
 it('rejects short, duplicate and self-intersecting drafts',()=>{expect(()=>validateDrawing('line',[1,1])).toThrow();expect(()=>validateDrawing('line',[1,1,1,1])).toThrow();expect(()=>validateDrawing('polygon',[0,0,2,2,0,2,2,0])).toThrow();expect(previewGeometry('point',[181,0])).toBeNull()});
 it('closes valid polygon without modifying input',()=>{const xy=[0,0,2,0,2,2];expect(validateDrawing('polygon',xy)).toEqual({type:'Polygon',coordinates:[[[0,0],[2,0],[2,2],[0,0]]]});expect(xy).toHaveLength(6)});
 it('honors configured mode, tolerance, off and self exclusion',()=>{const settings={enabled:true,mode:'midpoint',tolerance:10} as const;expect(snapLocalPoint([f],[1.03,.03],settings,project,unproject)).toEqual({point:[1,0],kind:'midpoint'});expect(snapLocalPoint([f],[1.03,.15],settings,project,unproject)).toBeUndefined();expect(snapLocalPoint([f],[1.03,.03],{...settings,enabled:false},project,unproject)).toBeUndefined();expect(snapLocalPoint([f],[1.03,.03],settings,project,unproject,'a')).toBeUndefined()});
 it('detects dirty attribute and geometry drafts independently',()=>{const r={attributes:{a:1},geometry:f.geometry};const a=JSON.stringify(r.attributes,null,2),g=JSON.stringify(r.geometry,null,2);expect(hasUnsavedFields(r,a,g)).toBe(false);expect(hasUnsavedFields(r,'{}',g)).toBe(true);expect(hasUnsavedFields(r,a,'{}')).toBe(true)});
});
