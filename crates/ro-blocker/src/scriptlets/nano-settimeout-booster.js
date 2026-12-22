// Implements nano-setTimeout-booster (alias nano-stb) from uBlock Origin's wiki, Resources Library: "nano-setTimeout-booster.js".
function roSetTimeoutBooster(needle, delay, ratio) {
    roBoostTimer('setTimeout', needle, delay, ratio);
}
