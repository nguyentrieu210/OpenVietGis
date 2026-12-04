// Load once, at the application entry, before rendering Arco components.
import "@arco-design/web-react/es/_util/react-19-adapter";
import "@arco-design/web-react/dist/css/arco.css";
import "../../design-tokens/workbench.css";
import upstreamViVN from "@arco-design/web-react/es/locale/vi-VN";
import enUS from "@arco-design/web-react/es/locale/en-US";

// Arco 2.66.18 does not yet include ColorPicker strings in vi-VN.
// Extend the missing section rather than weakening the Locale contract.
const viVN = {
  ...enUS,
  ...upstreamViVN,
  Calendar: {...enUS.Calendar, ...upstreamViVN.Calendar},
  ColorPicker: {
    history: "Màu đã dùng",
    preset: "Màu có sẵn",
    empty: "Trống",
    singleColor: "Màu đơn",
    gradientColor: "Màu chuyển sắc",
  },
};
export {viVN, enUS};
