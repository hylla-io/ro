document.documentElement.dataset.roExtension = chrome.runtime.id;
chrome.runtime.sendMessage({op: "ping"}).then(result => {
  document.documentElement.dataset.roWorker = JSON.stringify(result);
}).catch(error => {
  document.documentElement.dataset.roWorkerError = String(error);
});
