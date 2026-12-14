package app

// intelQuiet are the live areas that change nothing the AI/statistics models read.
var intelQuiet = map[string]bool{
	"intel": true, "devices": true, "printing": true, "planner": true,
	"reminders": true, "notices": true, "problems": true, "root": true,
	"team": true, "access": true, "backups": true, "signed-out": true,
	"posts": true, "follows": true, "chat": true,
}
