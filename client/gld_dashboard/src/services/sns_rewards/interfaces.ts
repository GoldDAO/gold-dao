import type { Principal } from '@dfinity/principal';
import type { ActorMethod } from '@dfinity/agent';
import type { IDL } from '@dfinity/candid';

export interface Args { 'token': string, 'neuron_id': NeuronId }
export interface Args_1 { 'claim_reward_args': Array<ClaimRewardArgs> }
export interface Args_2 { 'transfer_amounts': Array<[TokenSymbol, bigint]> }
export interface Args_3 { 'token_list': Array<[TokenSymbol, TokenInfo]> }
export type Args_4 = { 'Upgrade': UpgradeArgs } |
{ 'Init': InitArgs };
export interface BuildVersion {
  'major': number,
  'minor': number,
  'patch': number,
}
export interface ClaimRewardArgs {
  'token': TokenSymbol,
  'neuron_id': NeuronId,
}
export interface ClaimRewardError {
  'token': [] | [TokenSymbol],
  'error': ClaimRewardErrorType,
  'neuron_id': NeuronId,
}
export type ClaimRewardErrorType = { 'TokenSymbolInvalid': TokenSymbol } |
{ 'NeuronNotClaimed': null } |
{ 'NeuronOwnerInvalid': [] | [Principal] } |
{ 'NeuronHotKeyInvalid': null } |
{ 'TransferFailed': string } |
{ 'NeuronDoesNotExist': null } |
{ 'InternalError': string };
export interface InitArgs {
  'sns_gov_canister_id': Principal,
  'test_mode': boolean,
  'version': BuildVersion,
  'ogy_ledger_canister_id': Principal,
  'icp_ledger_canister_id': Principal,
  'sns_ledger_canister_id': Principal,
  'commit_hash': string,
}
export interface NeuronId { 'id': Uint8Array | number[] }
export type Response = { 'Ok': boolean } |
{ 'TokenSymbolInvalid': string } |
{ 'NeuronNotClaimed': null } |
{ 'NeuronOwnerInvalid': [] | [Principal] } |
{ 'NeuronHotKeyInvalid': null } |
{ 'TransferFailed': string } |
{ 'NeuronDoesNotExist': null } |
{ 'InternalError': string };
export type Response_1 = { 'Success': null } |
{ 'InternalError': string };
export type Response_2 = { 'Success': null } |
{ 'InternalError': string };
export type Result = { 'Ok': null } |
{ 'Err': Array<ClaimRewardError> };
export interface TokenInfo {
  'fee': bigint,
  'decimals': bigint,
  'ledger_id': Principal,
}
export type TokenSymbol = { 'ICP': null } |
{ 'OGY': null } |
{ 'WTN': null } |
{ 'GOLDAO': null } |
{ 'GLDT': null };
export interface UpgradeArgs {
  'version': BuildVersion,
  'commit_hash': string,
  'participation_enforcement_start': [] | [bigint],
}
export interface ConfirmParticipationSuccess {
  'neuron_ids': Array<NeuronId>,
  'confirmed_until': bigint,
}
export type ConfirmParticipationError = { 'NotActive': null } |
{ 'AlreadyInProgress': null } |
{ 'RateLimited': { 'retry_at': bigint } } |
{ 'NoNeurons': null } |
{ 'InternalError': string } |
{ 'AnonymousCaller': null };
export type ConfirmParticipationResult = { 'Ok': ConfirmParticipationSuccess } |
{ 'Err': ConfirmParticipationError };
export interface GetParticipationStatusArgs { 'neuron_ids': Array<NeuronId> }
export interface NeuronParticipation {
  'reward_share_bps': number,
  'expires_at': [] | [bigint],
  'confirmed_until': [] | [bigint],
  'neuron_id': NeuronId,
}
export interface GetParticipationStatusResponse {
  'now': bigint,
  'enforcement_start': [] | [bigint],
  'decay_period_ms': bigint,
  'confirmation_valid_until': [] | [bigint],
  'neurons': Array<NeuronParticipation>,
}
export interface _SERVICE {
  'claim_reward': ActorMethod<[Args], Response>,
  'claim_rewards_batch': ActorMethod<[Args_1], Result>,
  'set_daily_goldao_burn_rate': ActorMethod<[bigint], Response_1>,
  'set_reserve_transfer_amounts': ActorMethod<[Args_2], Response_1>,
  'set_reward_token_types': ActorMethod<[Args_3], Response_2>,
  'confirm_participation': ActorMethod<[], ConfirmParticipationResult>,
  'get_participation_status': ActorMethod<
    [GetParticipationStatusArgs],
    GetParticipationStatusResponse
  >,
}
export declare const idlFactory: IDL.InterfaceFactory;
export declare const init: (args: { IDL: typeof IDL }) => IDL.Type[];