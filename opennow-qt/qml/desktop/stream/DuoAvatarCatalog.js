// Generated from valkyr-duo-relay/assets/duo-avatars.json. Ids are the wire protocol; keep in sync.
.pragma library

var cell = 128;
var cols = 8;
var ids = ["gato-1", "gato-2", "gato-3", "gato-4", "zorro-1", "zorro-2", "zorro-3", "zorro-4", "oso-1", "oso-2", "oso-3", "oso-4", "conejo-1", "conejo-2", "conejo-3", "conejo-4", "valkiria-1", "valkiria-2", "valkiria-3", "valkiria-4", "ninja-1", "ninja-2", "ninja-3", "ninja-4", "robot-1", "robot-2", "robot-3", "robot-4", "mago-1", "mago-2", "mago-3", "mago-4", "astronauta-1", "astronauta-2", "astronauta-3", "astronauta-4", "pirata-1", "pirata-2", "pirata-3", "pirata-4", "criatura-1", "criatura-2", "criatura-3", "criatura-4", "gamer-1", "gamer-2", "gamer-3", "gamer-4"];

function indexOf(id) { return ids.indexOf(id); }
function randomId() { return ids[Math.floor(Math.random() * ids.length)]; }
