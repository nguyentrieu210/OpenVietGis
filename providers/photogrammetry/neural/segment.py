"""Offline semantic segmentation candidate using an operator-qualified ONNX
model. Fixed RGB raster, NCHW float32, output [1,classes,H,W] logits.
No model weights are bundled; classes and accuracy must be qualified separately.
"""
import argparse
import hashlib
import json
from pathlib import Path
import numpy as np
import onnxruntime as ort

def main(a):
    if not 2<=a.classes<=256 or not 1<=a.width<=1024 or not 1<=a.height<=1024 or a.width*a.height*a.classes>64_000_000 or not a.output.is_dir() or any(a.output.iterdir()):
        raise ValueError("limits/fresh output")
    if not a.model.is_file() or not 0<a.model.stat().st_size<=256*1024**2 or a.input.stat().st_size!=a.width*a.height*3:
        raise ValueError("input sizes")
    model=a.model.read_bytes();raw=a.input.read_bytes()
    if hashlib.sha256(model).hexdigest()!=a.model_sha256 or hashlib.sha256(raw).hexdigest()!=a.input_sha256 or len(raw)!=a.width*a.height*3:
        raise ValueError("digest")
    # The operator must qualify this exact RGB/255 preprocessing contract.
    x=np.frombuffer(raw,dtype=np.uint8).reshape(a.height,a.width,3).transpose(2,0,1)[None].astype(np.float32)/255
    opts=ort.SessionOptions();opts.intra_op_num_threads=2;opts.inter_op_num_threads=1
    sess=ort.InferenceSession(model,sess_options=opts,providers=["CPUExecutionProvider"])
    if len(sess.get_inputs())!=1 or len(sess.get_outputs())!=1:raise ValueError("model contract")
    y=sess.run(None,{sess.get_inputs()[0].name:x})[0]
    if y.shape!=(1,a.classes,a.height,a.width) or y.dtype!=np.float32 or not np.isfinite(y).all():raise ValueError("output contract")
    labels=np.argmax(y[0],axis=0).astype("u1")
    with (a.output/"labels.u8").open("xb") as f:f.write(labels.tobytes())
    with (a.output/"receipt.json").open("x",encoding="utf-8") as f:
        json.dump({"schema":1,"model_sha256":a.model_sha256,"input_sha256":a.input_sha256,
            "label_sha256":hashlib.sha256(labels.tobytes()).hexdigest(),"width":a.width,"height":a.height,
            "class_histogram":np.bincount(labels.ravel(),minlength=a.classes).tolist(),"accuracy":"unqualified"},f)
if __name__=="__main__":
    p=argparse.ArgumentParser()
    for n in ["model","input","output"]:p.add_argument("--"+n,type=Path,required=True)
    for n in ["model-sha256","input-sha256"]:p.add_argument("--"+n,required=True)
    for n in ["width","height","classes"]:p.add_argument("--"+n,type=int,required=True)
    main(p.parse_args())
