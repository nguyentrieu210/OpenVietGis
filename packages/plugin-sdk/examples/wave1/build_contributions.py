"""Create unsigned V2 contribution documents for an existing publisher namespace.
Review and signing remain separate; no release is installed or advertised.
"""
import argparse
import json
import re
from pathlib import Path

def build(publisher, package):
    if not re.fullmatch(r"[a-z][a-z0-9_]{1,31}",publisher):
        raise ValueError("invalid publisher identifier")
    key="partner_"+publisher+"_"+package["slug"]
    perm=f"ext.{key}.{package['capability']}"
    doc={"slot":"workspace","widgets":[
        {"kind":"text","id":"title","text":package["title"]},
        {"kind":"text","id":"instructions","text":package["instructions"]},
        {"kind":"input","id":"request","field":"request","label":"Yêu cầu JSON / JSON request"},
        {"kind":"button","id":"preview","label":"Xem trước / Preview","action":"preview"}],
        "actions":[{"id":"preview","command_id":package["command"],"permission":perm,"consent":"read",
                    "timeout_ms":30000,"input":{"request":{"kind":"text","required":True}}}]}

    for extra in package.get("additional_actions",[]):
        action_id=extra["id"]
        doc["widgets"].append({"kind":"button","id":action_id,"label":extra["label"],"action":action_id})
        doc["actions"].append({"id":action_id,"command_id":extra["command"],"permission":f"ext.{key}.{extra['capability']}",
            "consent":"read","timeout_ms":30000,"input":{"request":{"kind":"text","required":True}}})
    return doc

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("publisher");p.add_argument("output",type=Path)
    a=p.parse_args()
    data=json.loads(Path(__file__).with_name("candidates.json").read_text())
    a.output.mkdir(parents=True,exist_ok=False)
    for pkg in data["packages"]:
        folder=a.output/pkg["id"];folder.mkdir()
        (folder/"contribution.json").write_text(json.dumps(build(a.publisher,pkg),ensure_ascii=False,indent=2)+"\n")
        (folder/"request.example.json").write_text(json.dumps(pkg["sample"],ensure_ascii=False,indent=2)+"\n")
        for extra in pkg.get("additional_actions",[]):
            (folder/(extra["id"]+".example.json")).write_text(json.dumps(extra["sample"],ensure_ascii=False,indent=2)+"\n")
if __name__=="__main__":main()
