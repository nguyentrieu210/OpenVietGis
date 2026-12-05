import {describe,it,expect} from "vitest";
import {FrameProbe} from "./frameProbe";
describe("moving render-event probe",()=>{
 it("reports percentiles only with 30 samples",()=>{const p=new FrameProbe();for(let i=0;i<30;i++)p.push(i*16,true,true);expect(p.report()).toEqual({samples:29,qualified:false});p.push(480,true,true);expect(p.report()).toMatchObject({samples:30,qualified:true,p50Ms:16,p95Ms:16,p99Ms:16,medianEventHz:62.5,over25Ms:0})});
 it("does not count idle and hidden gaps",()=>{const p=new FrameProbe();p.push(0,true,true);p.push(16,true,true);p.push(100,false,true);p.push(1000,true,true);p.push(1016,true,false);p.push(2000,true,true);p.push(2016,true,true);expect(p.report()).toEqual({samples:2,qualified:false})});
 it("bounds sample memory",()=>{const p=new FrameProbe();for(let i=0;i<1300;i++)p.push(i*20,true,true);expect(p.report()).toMatchObject({samples:1200,qualified:true,p50Ms:20})});
});
