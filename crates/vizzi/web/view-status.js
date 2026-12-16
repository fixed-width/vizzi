export const SOURCE_READY_LABEL = 'Ready';

export function workspaceLabel(status) {
 if(status.error)return 'Refresh failed; showing captured source';
 return status.measurements?.permission_denied?.count?'Partial index':SOURCE_READY_LABEL;
}
export function permissionWarning(status) {
 const denied=status.measurements?.permission_denied;
 if(!denied?.count)return null;
 const more=denied.count-denied.paths.length;
 return `Permission denied. Skipped ${denied.paths.join(', ')}${more?` and ${more} more`:''}.`;
}
export function reviewLabel(status) {
 if(status.error)return 'Comparison failed';
 return status.pending && !status.active?'Preparing comparison…':null;
}
