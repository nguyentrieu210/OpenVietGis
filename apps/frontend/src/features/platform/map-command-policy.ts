import {navigateTarget} from "../../../../web-next/src/plugins/partner-map-bridge";

const readMethods = new Set(["gis_layers", "gis_features", "gis_feature", "gis_query"]);
export const reviewableMapCommand = (method:string) => readMethods.has(method);
export function checkedNavigation(input:unknown) {
  const target=navigateTarget(input);
  if(!target)throw Error("Góc nhìn ngoài phạm vi bản đồ.");
  return target;
}
