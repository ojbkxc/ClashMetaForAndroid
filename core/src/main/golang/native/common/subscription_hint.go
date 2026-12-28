package common

import (
	"regexp"
	"strings"
)

// Keep in sync with RouteNodePresentation. Match exact information-shaped
// labels rather than substring keywords that could name a real node.
var subscriptionHintLabel = regexp.MustCompile(`(?i)^((剩[余餘]流量|[剩餘余]用流量|remaining (traffic|data))\s*[:：]\s*\d+([.,]\d+)?\s*([KMGTPE]i?B|B)|(距离下次重置剩[余餘]|距離下次重置剩[余餘]|下次重置|days until reset)\s*[:：]\s*\d+\s*(天|日|days?)|(套餐到期|订阅到期|訂閱到期|subscription expires|expires on)\s*[:：]\s*\d{4}[-/]\d{1,2}[-/]\d{1,2})$`)

func IsSubscriptionHint(name string) bool {
	return subscriptionHintLabel.MatchString(strings.TrimSpace(name))
}
