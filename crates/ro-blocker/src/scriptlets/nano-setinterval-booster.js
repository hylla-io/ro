// Implements nano-setInterval-booster (alias nano-sib) from uBlock Origin's wiki, Resources Library: "nano-setInterval-booster.js".
function roSetIntervalBooster(needle, interval, ratio) {
    roBoostTimer('setInterval', needle, interval, ratio);
}
