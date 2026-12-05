import type {Maneuver} from "./navigation";

// Valhalla publishes numeric maneuver IDs. Geoapify's instruction_details uses named IDs.
const valhallaLabels: Readonly<Record<number, string>> = {
  1: "Xuất phát", 2: "Xuất phát", 3: "Xuất phát",
  4: "Đến điểm dừng", 5: "Đến điểm dừng ở bên phải", 6: "Đến điểm dừng ở bên trái",
  7: "Tiếp tục khi đường đổi tên", 8: "Đi tiếp",
  9: "Chếch phải", 10: "Rẽ phải", 11: "Rẽ gắt sang phải",
  12: "Quay đầu sang phải", 13: "Quay đầu sang trái",
  14: "Rẽ gắt sang trái", 15: "Rẽ trái", 16: "Chếch trái",
  17: "Đi thẳng lên đường dẫn", 18: "Vào đường dẫn bên phải", 19: "Vào đường dẫn bên trái",
  20: "Ra ở lối bên phải", 21: "Ra ở lối bên trái",
  22: "Giữ hướng đi thẳng", 23: "Đi về phía nhánh phải", 24: "Đi về phía nhánh trái",
  25: "Nhập vào dòng xe", 26: "Vào vòng xuyến", 27: "Ra khỏi vòng xuyến",
  28: "Lên phà", 29: "Rời phà",
  30: "Lên phương tiện công cộng", 31: "Chuyển tuyến", 32: "Tiếp tục trên phương tiện hiện tại",
  33: "Đi đến điểm lên xe", 34: "Đi đến điểm chuyển tuyến",
  35: "Rời điểm xuống xe", 36: "Đi tiếp từ điểm xuống xe",
  37: "Nhập vào dòng xe bên phải", 38: "Nhập vào dòng xe bên trái",
  39: "Vào thang máy", 40: "Đi theo cầu thang bộ", 41: "Đi theo thang cuốn",
  42: "Vào tòa nhà", 43: "Ra khỏi tòa nhà", 44: "Chuyển tầng", 45: "Đỗ xe",
};

const geoapifyTypes: Readonly<Record<string, number>> = {
  StartAt: 1, StartAtRight: 2, StartAtLeft: 3,
  DestinationReached: 4, DestinationReachedRight: 5, DestinationReachedLeft: 6,
  Straight: 8, SlightRight: 9, Right: 10, SharpRight: 11,
  TurnAroundRight: 12, TurnAroundLeft: 13, SharpLeft: 14, Left: 15, SlightLeft: 16,
  ExitRight: 20, ExitLeft: 21, StayRight: 23, StayLeft: 24, Merge: 25,
  FerryEnter: 28, FerryExit: 29, Transit: 30, TransitTransfer: 31, TransitRemainOn: 32,
  TransitConnectionStart: 33, TransitConnectionTransfer: 34, TransitConnectionDestination: 35,
  PostTransitConnectionDestination: 36, MergeRight: 37, MergeLeft: 38,
};

export function vietnameseManeuver(step: Maneuver): string | undefined {
  const {type, roundabout_exit_count: exitCount} = step;
  if (type === "Roundabout") return "Đi qua vòng xuyến";
  if (type === 26 && typeof exitCount === "number" && Number.isSafeInteger(exitCount) && exitCount > 0) {
    return `Vào vòng xuyến, ra ở lối thứ ${exitCount}`;
  }
  const code = typeof type === "number" ? type :
    typeof type === "string" && Object.hasOwn(geoapifyTypes, type) ? geoapifyTypes[type] : undefined;
  return code === undefined ? undefined : valhallaLabels[code];
}
